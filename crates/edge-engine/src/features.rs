//! Which filament each feature of a region prints in ("Filament for
//! Features": `wall_filament`, `outer_wall_filament`,
//! `sparse_infill_filament`, `solid_infill_filament`,
//! `top_surface_filament`, `bottom_surface_filament`,
//! `ironing_filament`).
//!
//! Ported from PrintObject.cpp (`apply_to_print_region_config`,
//! `keep_object_feature_filaments`, `region_config_from_model_volume`),
//! PrintRegion.cpp (`fill_filament_source`) and PrintApply.cpp
//! (`paint_surface_filaments`, `has_explicit_sparse_infill_filament`).
//!
//! A region ([`crate::regions::Region`]) is worked out as one, in the
//! filament of its walls, and what is not in that filament is taken out
//! into regions of its own once all of its lines are made ([`part_out`]):
//! the tool order, the prime tower and what is flushed then come of
//! them as of any region's.

use std::collections::BTreeMap;

use edge_config::{FloatOrPercent, Settings, Value};
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_geom::Point2;
use edge_infill::IronedSurface;

use crate::regions::{Regions, StageSettings};
use crate::sublayers::{Laid, Nth, Rise, loop_in, path_in, rises as rises_of};

/// The settings that name a feature's filament.
pub(crate) const KEYS: [&str; 7] = [
    "wall_filament",
    "outer_wall_filament",
    "sparse_infill_filament",
    "solid_infill_filament",
    "top_surface_filament",
    "bottom_surface_filament",
    "ironing_filament",
];

/// The filament of each feature, from 1, as the settings give them: 0
/// for the outer wall follows the walls, for the top and bottom surfaces
/// the outer wall, and for ironing the surface it irons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Features {
    pub(crate) wall: usize,
    outer: usize,
    pub(crate) sparse: usize,
    pub(crate) solid: usize,
    top: usize,
    bottom: usize,
    ironing: usize,
    /// The filament given over them all (`extruder`).
    given: usize,
}

impl Features {
    /// Whether the walls and the infill of both are printed in the same
    /// filaments (PrintObject.cpp `modifier_paint_notes`).
    pub(crate) fn prints_as(&self, other: &Self) -> bool {
        let of = |own: &Self| [own.wall, own.outer, own.sparse, own.solid];
        of(self) == of(other)
    }
}

pub(crate) fn number(text: &str) -> usize {
    text.trim().parse().unwrap_or(0)
}

impl Features {
    /// Everything in one filament.
    pub(crate) fn all_in(filament: usize) -> Self {
        Self {
            wall: filament,
            outer: 0,
            sparse: filament,
            solid: filament,
            top: 0,
            bottom: 0,
            ironing: 0,
            given: filament,
        }
    }

    /// With each filament named what `of` makes of it.
    pub(crate) fn each(mut self, of: impl Fn(usize) -> usize) -> Self {
        for filament in [
            &mut self.wall,
            &mut self.outer,
            &mut self.sparse,
            &mut self.solid,
            &mut self.top,
            &mut self.bottom,
            &mut self.ironing,
            &mut self.given,
        ] {
            if *filament > 0 {
                *filament = of(*filament);
            }
        }
        self
    }

    /// The plate's own, for what is given no filament.
    pub(crate) fn of_plate(plate: &Settings) -> Self {
        let mut features = Self::all_in(1);
        for key in KEYS {
            if let Some(value) = plate.text(key) {
                features.set(key, value);
            }
        }
        // As [`solid_follows_sparse`], for settings not filled in yet.
        if plate.text("solid_infill_filament").is_none() {
            features.solid = features.sparse;
        }
        features
    }

    /// Those of a region printed in `filament` that sets `overrides`.
    pub(crate) fn of(filament: usize, overrides: &BTreeMap<String, String>) -> Self {
        let mut features = Self::all_in(filament);
        for key in &KEYS[1..] {
            if let Some(value) = overrides.get(*key) {
                features.set(key, value);
            }
        }
        features
    }

    /// Puts them among a region's `overrides`, those alone that are not
    /// what a region all in the walls' filament has.
    pub(crate) fn store(&self, overrides: &mut BTreeMap<String, String>) {
        let plain = Self::all_in(self.wall);
        for key in KEYS {
            let value = { *self }.at(key).map(|own| *own);
            match value.filter(|_| value != { plain }.at(key).map(|own| *own)) {
                Some(value) => overrides.insert(key.to_owned(), value.to_string()),
                None => overrides.remove(key),
            };
        }
    }

    fn at(&mut self, key: &str) -> Option<&mut usize> {
        Some(match key {
            "wall_filament" => &mut self.wall,
            "outer_wall_filament" => &mut self.outer,
            "sparse_infill_filament" => &mut self.sparse,
            "solid_infill_filament" => &mut self.solid,
            "top_surface_filament" => &mut self.top,
            "bottom_surface_filament" => &mut self.bottom,
            "ironing_filament" => &mut self.ironing,
            _ => return None,
        })
    }

    /// Sets one from its setting's text. The walls, the sparse and the
    /// solid infill have no 0 ("default"): one leaves them as they are.
    fn set(&mut self, key: &str, value: &str) {
        let filament = number(value);
        if filament == 0
            && matches!(
                key,
                "wall_filament" | "sparse_infill_filament" | "solid_infill_filament"
            )
        {
            return;
        }
        if let Some(own) = self.at(key) {
            *own = filament;
        }
    }

    /// Lays over them what an object, a part, a modifier or a height
    /// range sets: its own filament, which every feature goes over to,
    /// and then the features it names (`apply_to_print_region_config`).
    /// Its filament may be among `pairs` as `extruder`, as a height
    /// range's is.
    pub(crate) fn lay(&mut self, filament: Option<usize>, pairs: &[(String, String)]) {
        let named = pairs.iter().find(|(key, _)| key == "extruder");
        let filament = filament.or(named.map(|(_, value)| number(value)));
        if let Some(filament) = filament.filter(|filament| *filament > 0) {
            *self = Self::all_in(filament);
        }
        for (key, value) in pairs {
            self.set(key, value);
        }
    }

    /// Those of a printed part: the plate's, its object's and its own,
    /// each laid over the last. A part's own filament leaves the features
    /// its object names as the object has them, unless the part names
    /// them itself (`keep_object_feature_filaments`).
    pub(crate) fn of_part(
        plate: &Settings,
        object: (Option<usize>, &[(String, String)]),
        part: (Option<usize>, &[(String, String)]),
    ) -> Self {
        let mut features = Self::of_plate(plate);
        features.lay(object.0, object.1);
        features.lay(part.0, part.1);
        if part.0.is_some() {
            for (key, value) in object.1 {
                if !part.1.iter().any(|(own, _)| own == key) {
                    features.set(key, value);
                }
            }
        }
        features
    }

    /// A feature that names a filament the print has not goes to the
    /// first, or to what it follows (`region_config_from_model_volume`).
    /// A filament a model is given that the project has not was taken back,
    /// and said, before this ([`crate::missing_filaments`]); one that is
    /// here still is of settings that do not agree on their filaments, and
    /// stays, for the G-code to be refused over.
    pub(crate) fn within(mut self, count: usize) -> Self {
        let given = self.given;
        for key in KEYS {
            let missing = match key {
                "wall_filament" | "sparse_infill_filament" | "solid_infill_filament" => 1,
                _ => 0,
            };
            if let Some(own) = self
                .at(key)
                .filter(|own| **own > count.max(1) && **own != given)
            {
                *own = missing;
            }
        }
        self
    }

    /// Those of what is painted in `filament` on a region with these:
    /// the paint colours all that shows, the outer wall and the surfaces
    /// whatever was set for them (PrintApply.cpp `paint_surface_filaments`),
    /// and the sparse infill too unless a filament was chosen for that
    /// (`own_sparse`, [`Self::own_sparse`]). What is laid by a picture (`keeps`)
    /// stays with it: the window that lays a picture on a part paints the part
    /// in it as well, and the paint is what the picture leaves bare.
    pub(crate) fn painted(
        &self,
        filament: usize,
        own_sparse: bool,
        keeps: impl Fn(usize) -> bool,
    ) -> Self {
        let kept = |own: usize, other: usize| if keeps(own) { own } else { other };
        Self {
            wall: kept(self.wall, filament),
            outer: kept(self.outer, 0),
            sparse: if own_sparse { self.sparse } else { filament },
            solid: kept(self.solid, filament),
            ironing: self.ironing,
            ..Self::all_in(filament)
        }
    }

    /// Whether a part's sparse infill has a filament chosen for it, by the
    /// process, its object or itself, and not just the one everything of
    /// the part is in (`has_explicit_sparse_infill_filament`). The process
    /// names filament 1 where nobody chose, so its 1 is no choice, while an
    /// object's or a part's 1 is; a filament given to the object or the
    /// part drops what was chosen beneath it, but a part's does not drop
    /// its object's choice.
    pub(crate) fn own_sparse(
        plate: &Settings,
        object: (Option<usize>, &[(String, String)]),
        part: (Option<usize>, &[(String, String)]),
    ) -> bool {
        const KEY: &str = "sparse_infill_filament";
        let given = |filament: Option<usize>| filament.is_some_and(|filament| filament > 0);
        let named = |pairs: &[(String, String)]| {
            (pairs.iter().find(|(key, _)| key == KEY)).map(|(_, value)| number(value) > 0)
        };
        let of_object = named(object.1);
        if let Some(chosen) = named(part.1) {
            return chosen;
        }
        if let Some(chosen) = of_object {
            return chosen;
        }
        !given(object.0) && !given(part.0) && plate.text(KEY).map_or(0, number) > 1
    }

    /// The same, of a part given `filament` where that is not its walls'.
    pub(crate) fn given_as(mut self, filament: usize) -> Self {
        self.given = filament;
        self
    }

    /// Surfaces follow the outer wall, but not into its picture, `is` being
    /// what tells one: that would have them in whichever of its filaments'
    /// turn the layer is, as the reference has them.
    pub(crate) fn beside_a_picture(mut self, is: impl Fn(usize) -> bool) -> Self {
        let filament = self.given;
        if is(self.outer_wall()) {
            for own in [&mut self.top, &mut self.bottom] {
                if *own == 0 {
                    *own = filament;
                }
            }
        }
        self
    }

    pub(crate) fn outer_wall(&self) -> usize {
        if self.outer > 0 {
            self.outer
        } else {
            self.wall
        }
    }

    /// The filament of each feature a line of which is of a width of its
    /// own, in the order of `edge_extrusion::Feature::ALL`.
    pub(crate) fn lines(&self) -> [usize; 6] {
        [
            self.outer_wall(),
            self.wall,
            self.sparse,
            self.solid,
            self.top_surface(),
            self.bottom_surface(),
        ]
    }

    fn top_surface(&self) -> usize {
        if self.top > 0 {
            self.top
        } else {
            self.outer_wall()
        }
    }

    pub(crate) fn bottom_surface(&self) -> usize {
        if self.bottom > 0 {
            self.bottom
        } else {
            self.outer_wall()
        }
    }

    /// The filament ironing over `surface` is laid in.
    pub(crate) fn ironing(&self, surface: IronedSurface) -> usize {
        match surface {
            _ if self.ironing > 0 => self.ironing,
            IronedSurface::Top => self.top_surface(),
            IronedSurface::Bottom => self.bottom_surface(),
            IronedSurface::Solid => self.solid,
        }
    }

    /// The filaments of what fills a region: two regions are filled as
    /// one only where these are the same.
    pub(crate) fn fill(&self) -> [usize; 4] {
        [
            self.sparse,
            self.solid,
            self.top_surface(),
            self.bottom_surface(),
        ]
    }

    /// The filaments a surface of `kind` is filled in: its lines', and that
    /// of what fills the gaps they leave.
    pub(crate) fn fill_of(&self, kind: edge_infill::SurfaceKind) -> [usize; 2] {
        use edge_infill::SurfaceKind;
        let role = match kind {
            SurfaceKind::Sparse => return [self.sparse; 2],
            SurfaceKind::Top => Role::TopSolidInfill,
            SurfaceKind::Bottom => Role::BottomSurface,
            SurfaceKind::OverSupport => Role::BottomOverSupport,
            SurfaceKind::Bridge => Role::BridgeInfill,
            SurfaceKind::InternalSolid => Role::SolidInfill,
            SurfaceKind::InternalBridge => Role::InternalBridge,
        };
        [self.line(role), self.line(Role::GapFill)]
    }

    /// The filament given over them all.
    pub(crate) fn given(&self) -> usize {
        self.given
    }

    /// The filament a wall of `depth` (0 the outermost) is laid in.
    fn wall_at(&self, depth: usize) -> usize {
        if depth == 0 {
            self.outer_wall()
        } else {
            self.wall
        }
    }

    /// The filament a line of fill of `role` is laid in, ironing aside
    /// (`fill_filament_source`).
    fn line(&self, role: Role) -> usize {
        match role {
            Role::ExternalPerimeter => self.outer_wall(),
            Role::Perimeter | Role::OverhangPerimeter | Role::GapFill => self.wall,
            Role::TopSolidInfill => self.top_surface(),
            Role::BottomSurface | Role::BottomOverSupport | Role::BridgeInfill => {
                self.bottom_surface()
            }
            Role::SolidInfill | Role::InternalBridge => self.solid,
            _ => self.sparse,
        }
    }

    /// As a region of `settings` lays them: solid infill inside a part
    /// whose infill is solid throughout goes with it.
    pub(crate) fn laid_by(mut self, settings: &Settings) -> Self {
        let density = match settings.float_or_percent("sparse_infill_density") {
            Ok(Some(FloatOrPercent::Percent(density) | FloatOrPercent::Value(density))) => density,
            _ => return self,
        };
        if (density - 100.0).abs() < 1e-4 {
            self.solid = self.sparse;
        }
        self
    }

    /// Whether everything is in the walls' filament.
    pub(crate) fn one(&self) -> bool {
        self.used().len() == 1
    }

    /// The filaments they name, from the lowest.
    pub(crate) fn used(&self) -> Vec<usize> {
        let mut used = vec![self.wall, self.outer_wall()];
        used.extend(self.fill());
        used.extend((self.ironing > 0).then_some(self.ironing));
        used.sort_unstable();
        used.dedup();
        used
    }
}

impl Features {
    /// Those of [`Self::used`] that print: not the sparse infill's where
    /// nothing is `filled` (PrintRegion.cpp
    /// `collect_object_printing_extruders`).
    pub(crate) fn printed(mut self, filled: bool) -> Vec<usize> {
        if !filled {
            self.sparse = self.wall;
        }
        self.used()
    }
}

/// The filament an object's brim is laid in (`brim_filament_id`, the
/// plate's or the object's own), where one is chosen and the object asks
/// for a brim (Print.cpp `append_brim_filament_extruders`).
pub(crate) fn brim_filament(
    plate: &Settings,
    own: Option<&crate::OwnObject>,
    brim: &edge_adhesion::AdhesionSettings,
) -> Option<usize> {
    const KEY: &str = "brim_filament_id";
    let named = own.and_then(|own| own.settings.iter().find(|(key, _)| key == KEY));
    let chosen = match named {
        Some((_, value)) => number(value),
        None => plate.text(KEY).map_or(0, number),
    };
    let asked = match brim.brim {
        edge_adhesion::BrimKind::None => false,
        // Ears put by hand have a size of their own.
        edge_adhesion::BrimKind::Auto | edge_adhesion::BrimKind::Painted => true,
        _ => brim.brim_width > 0.0,
    };
    (asked && (1..=crate::regions::filaments_in(plate)).contains(&chosen)).then_some(chosen)
}

/// Whether a modifier with `filament` that sets `settings` names a filament
/// to print something in (PrintObject.cpp `model_volume_sets_filament`).
pub(crate) fn names_filament(filament: Option<usize>, settings: &[(String, String)]) -> bool {
    const KEYS: [&str; 8] = [
        "extruder",
        "wall_filament",
        "outer_wall_filament",
        "sparse_infill_filament",
        "solid_infill_filament",
        "top_surface_filament",
        "bottom_surface_filament",
        "ironing_filament",
    ];
    filament.is_some_and(|filament| filament > 0)
        || (settings.iter()).any(|(key, value)| KEYS.contains(&key.as_str()) && number(value) > 0)
}

/// Settings that name the sparse infill's filament alone name the solid's
/// too (PrintConfig.cpp `normalize_fdm`). For before they are filled in
/// from the defaults, which name both.
pub(crate) fn solid_follows_sparse(settings: &mut Settings) {
    if settings.get("solid_infill_filament").is_none()
        && let Some(sparse) = settings.get("sparse_infill_filament").cloned()
    {
        settings.insert("solid_infill_filament", sparse);
    }
}

/// The setting a project from before the surfaces had filaments has not:
/// one saved since always names it, 0 included.
const SINCE: &str = "top_surface_filament";

/// A project saved before the top and bottom surfaces had filaments of
/// their own, by EdgeSlicer or by a slicer that has none, printed them
/// with the solid infill's: it keeps that look, in the project's settings
/// (not where `replaced` by a preset) and wherever something on the plate
/// names the solid infill's filament (PrintConfig.hpp
/// `keep_legacy_surface_filaments`, bbs_3mf.cpp).
pub(crate) fn keep_legacy(project: &mut Settings, replaced: bool, own: &mut [crate::OwnObject]) {
    const SKINS: [&str; 2] = ["top_surface_filament", "bottom_surface_filament"];
    const SOLID: &str = "solid_infill_filament";
    if project.unnoted(SINCE).is_some() {
        return;
    }
    let solid = project.text(SOLID).map(number).unwrap_or(0);
    if solid > 0 && !replaced {
        for key in SKINS {
            project.insert(key, Value::One(solid.to_string()));
        }
    }
    let keep = |pairs: &mut Vec<(String, String)>| {
        let solid = pairs.iter().find(|(key, _)| key == SOLID);
        let solid = solid.map_or(0, |(_, value)| number(value));
        for key in SKINS {
            if solid > 0 && !pairs.iter().any(|(own, _)| own == key) {
                pairs.push((key.to_owned(), solid.to_string()));
            }
        }
    };
    for object in own {
        keep(&mut object.settings);
        for volume in &mut object.volumes {
            keep(&mut volume.settings);
        }
        for range in &mut object.ranges {
            keep(&mut range.settings);
        }
    }
}

/// What one region prints in one filament: its walls and its lines, layer
/// by layer.
type Taken = Vec<(edge_perimeter::Perimeters, Vec<ExtrusionPath>)>;

/// The slots of a stage as they are made, one to a region
/// (`crate::pipeline::ObjectStage`).
pub(crate) struct Slots<'a> {
    pub(crate) keys: &'a mut Vec<usize>,
    pub(crate) used: &'a mut Vec<usize>,
    pub(crate) shares: &'a mut Vec<Vec<Vec<edge_geom::ExPolygon>>>,
    pub(crate) stages: &'a mut Vec<StageSettings>,
    pub(crate) walls_by: &'a mut Vec<Vec<edge_perimeter::Perimeters>>,
    pub(crate) surfaces_by: &'a mut Vec<Vec<Vec<edge_infill::Surface>>>,
    pub(crate) fills_by: &'a mut Vec<Vec<Vec<ExtrusionPath>>>,
    /// The filament of each ironing line, the last on a layer, by layer.
    pub(crate) ironed: &'a [Vec<Vec<usize>>],
}

/// What is laid by a picture in each region, by its key, and how high the top
/// of each layer is on the plate as the parts stand on it, in mm.
#[derive(Default)]
pub(crate) struct Pictured {
    pub(crate) regions: BTreeMap<usize, crate::picture::OnRegion>,
    /// For each slot the first of those its walls are laid with
    /// (`crate::regions::wall_groups`).
    pub(crate) groups: Vec<usize>,
    pub(crate) tops: Vec<f64>,
}

/// Takes what a region prints in filaments that are not its walls' out of
/// it, into a slot of its own for each.
pub(crate) fn part_out(
    slots: &mut Slots<'_>,
    regions: &mut Regions,
    layers: &[edge_slice::LayerRegions],
    turns: &crate::mixed::Turns<'_>,
    sublayers: &crate::sublayers::Sublayers<'_>,
    heights: &[f64],
    pictures: &Pictured,
) -> crate::sublayers::Rises {
    let ironed = slots.ironed;
    let mut rises = crate::sublayers::Rises::new();
    for slot in 0..slots.keys.len() {
        let key = slots.keys[slot];
        let features = regions.laid(key);
        let mixes = features
            .used()
            .iter()
            .any(|filament| turns.mixes(*filament))
            || ironed.get(slot).is_some_and(|layers| {
                (layers.iter().flatten()).any(|filament| turns.mixes(*filament))
            });
        if features.one() && !mixes {
            continue;
        }
        let home = regions.home(key);
        let picture = pictures.regions.get(&key);
        // The slots whose lines the picture may lie on in this one, and what
        // each is in where the picture leaves it bare.
        let group = |slot: usize| pictures.groups.get(slot).copied().unwrap_or(slot);
        let beside: Vec<(usize, usize)> = (0..pictures.groups.len().min(slots.shares.len()))
            .filter(|other| picture.is_some() && group(*other) == group(slot))
            .filter_map(|other| Some((other, pictures.regions.get(&slots.keys[other])?.base)))
            .collect();
        // The filament the region's own slot is left with.
        let stays = regions.first_of(features.wall);
        // Fill goes with the innermost wall where each wall has its own turns.
        let innermost = slots.stages[slot].walls.wall_loops.saturating_sub(1);
        let mut taken: BTreeMap<usize, Taken> = BTreeMap::new();
        // And what is laid in thinner layers, with where in its layer.
        let mut thinner: BTreeMap<Nth, Taken> = BTreeMap::new();
        let mut lies: BTreeMap<Nth, Vec<Option<Rise>>> = BTreeMap::new();
        for (index, height) in heights.iter().copied().enumerate().take(layers.len()) {
            let passes = |filament: usize, at: Option<Point2>| {
                sublayers.at(regions, key, filament, (index, height), at)
            };
            let walls = &mut slots.walls_by[slot][index];
            let fills = &mut slots.fills_by[slot][index];
            let ironing: &[usize] = ironed
                .get(slot)
                .and_then(|layers| layers.get(index))
                .map_or(&[], Vec::as_slice);
            let into = filaments_of(&features, walls, fills, ironing);
            let of_walls = walls.over_air.len() + walls.gap_fill.len();
            let roles = picture.map(|_| roles_of(of_walls, fills, ironing.len()));
            // What a picture leaves bare is in the part's own filament, or in
            // the one it is painted in there. The reference has all that is
            // laid as one in the first region's, of those there on the layer:
            // here what is not seen.
            let shares = &*slots.shares;
            let keys = &*slots.keys;
            let hidden = picture.map(|picture| {
                let first = beside
                    .iter()
                    .find(|(own, _)| !shares[*own][index].is_empty());
                turns.at(first.map_or(picture.base, |(_, base)| *base), home, index)
            });
            let on = |at: [f64; 2]| {
                let at = Point2::from_mm(at[0], at[1]);
                (beside.iter().filter(|_| beside.len() > 1)).find(|(other, _)| {
                    (shares[*other][index].iter())
                        .any(|region| crate::support_bridges::holds(region, at))
                })
            };
            let base_at = |at: [f64; 2]| {
                on(at)
                    .map(|(_, base)| turns.at(*base, home, index))
                    .or(hidden)
                    .unwrap_or(stays)
            };
            let picture_at =
                |at: [f64; 2]| on(at).and_then(|(other, _)| pictures.regions.get(&keys[*other]));
            let base = hidden.map(|hidden| crate::picture::Base {
                hidden,
                at: &base_at,
                on: &picture_at,
            });
            let on_layer = (index, pictures.tops.get(index).copied().unwrap_or_default());
            let seen = |at: [f64; 2]| {
                let at = Point2::from_mm(at[0], at[1]);
                (layers.get(index + 1)).is_none_or(|above| {
                    !(above.regions.iter()).any(|region| crate::support_bridges::holds(region, at))
                })
            };
            for (at, path) in std::mem::take(fills).into_iter().enumerate() {
                let pieces = picture.zip(roles.as_ref()).zip(base.as_ref()).and_then(
                    |((picture, roles), base)| match roles[at] {
                        Some(role) => picture.fill(&path, role, on_layer.1, base),
                        // A wall that is no loop.
                        None if picture.has_walls() && into[at] == picture.row => {
                            let line = std::slice::from_ref(&path);
                            Some(match path.role {
                                Role::ExternalPerimeter => {
                                    (picture.wall(line, on_layer, base, seen).into_iter())
                                        .flat_map(|(filament, lines)| {
                                            lines.into_iter().map(move |line| (filament, line))
                                        })
                                        .collect()
                                }
                                _ => vec![(base.hidden, path.clone())],
                            })
                        }
                        None => None,
                    },
                );
                if let Some(pieces) = pieces {
                    for (filament, piece) in pieces {
                        if filament == stays {
                            fills.push(piece);
                        } else {
                            layer_of(&mut taken, filament, layers.len(), index)
                                .1
                                .push(piece);
                        }
                    }
                    continue;
                }
                let filled = passes(into[at], path.points.first().copied())
                    .filter(|_| at < of_walls || sublayers.fills(into[at]));
                let filament = match filled {
                    Some(Laid {
                        passes: [whole], ..
                    }) => whole.filament,
                    Some(laid) => {
                        for (order, (pass, (filament, rise))) in
                            laid.passes.iter().zip(rises_of(&laid)).enumerate()
                        {
                            let last = order + 1 == laid.passes.len();
                            let share = pass.height / laid.height;
                            if let Some(own) = path_in(&path, share, last, laid.height) {
                                layer_of(&mut thinner, filament, layers.len(), index)
                                    .1
                                    .push(own);
                                layer_in(&mut lies, filament, layers.len())[index] = Some(rise);
                            }
                        }
                        continue;
                    }
                    None => match open_wall(path.role).filter(|_| at < of_walls) {
                        // As a loop there is.
                        Some(_) if into[at] != features.wall => turns.at(into[at], home, index),
                        Some(depth) => turns.at_wall(into[at], home, index, depth),
                        // The band behind light walls goes by the whole pattern.
                        None if path.is_band() => turns.at(into[at], home, index),
                        None => turns.at_wall(into[at], home, index, innermost),
                    },
                };
                if filament == stays {
                    fills.push(path);
                } else {
                    layer_of(&mut taken, filament, layers.len(), index)
                        .1
                        .push(path);
                }
            }
            if features.outer_wall() == features.wall && !turns.mixes(features.wall) {
                continue;
            }
            let split = |line: &ExtrusionLoop| {
                passes(
                    features.wall_at(line.depth),
                    line.polygon.points.first().copied(),
                )
                .filter(|laid| laid.passes.len() > 1)
            };
            // A wall in a filament of its own goes by the whole pattern.
            let of = |line: &ExtrusionLoop| match features.wall_at(line.depth) {
                own if let Some(Laid {
                    passes: [whole], ..
                }) = passes(own, line.polygon.points.first().copied()) =>
                {
                    whole.filament
                }
                own if own != features.wall => turns.at(own, home, index),
                own => turns.at_wall(own, home, index, line.depth),
            };
            // The filament each loop is laid in. The walls a picture is laid on
            // are cut where it changes, from where they start
            // (`edge_gcode::wall_starts`), and are none; one the picture has
            // all in one filament stays a loop.
            let by_picture = picture
                .zip(base.as_ref())
                .filter(|(own, _)| own.has_walls());
            let mut laid_in: Vec<Option<usize>> = Vec::with_capacity(walls.loops.len());
            for line in &walls.loops {
                let own = features.wall_at(line.depth);
                // The first wall inside backs the outer one, whatever it is
                // named for: one line alone lets show through what is under it.
                let theirs = by_picture.filter(|(by, _)| by.row == own || by.takes(line.depth));
                let Some((picture, base)) = theirs else {
                    let filament = of(line);
                    // Whole in its filament, and as wide as the picture has it.
                    let striped = (picture.filter(|by| by.has_stripes() && line.depth == 0))
                        .zip(line.starts)
                        .filter(|_| split(line).is_none())
                        .and_then(|(by, start)| {
                            let lines = edge_gcode::opened(line, start.at);
                            by.striped(&lines, on_layer, filament, &picture_at, seen)
                        });
                    laid_in.push(striped.is_none().then_some(filament));
                    match striped {
                        Some(lines) if filament == stays => fills.extend(lines),
                        Some(lines) => layer_of(&mut taken, filament, layers.len(), index)
                            .1
                            .extend(lines),
                        None => {}
                    }
                    continue;
                };
                let start = line.starts.filter(|_| picture.takes(line.depth));
                let pieces = start.map_or_else(Vec::new, |start| {
                    let lines = edge_gcode::opened(line, start.at);
                    picture.wall(&lines, on_layer, base, seen)
                });
                if let [] | [_] = &pieces[..] {
                    let whole = pieces.first().map(|(filament, _)| *filament);
                    laid_in.push(Some(whole.unwrap_or(base.hidden)));
                    continue;
                }
                laid_in.push(None);
                for (filament, lines) in pieces {
                    if filament == stays {
                        fills.extend(lines);
                    } else {
                        layer_of(&mut taken, filament, layers.len(), index)
                            .1
                            .extend(lines);
                    }
                }
            }
            let loops = std::mem::take(&mut walls.loops);
            let islands = std::mem::take(&mut walls.islands);
            for island in islands {
                let (theirs, laid_in) = (&loops[island.clone()], &laid_in[island]);
                // All the walls of an island a pass lays, as one island.
                if let Some(laid) = theirs.iter().find_map(split) {
                    for (pass, (filament, rise)) in laid.passes.iter().zip(rises_of(&laid)) {
                        let share = pass.height / laid.height;
                        let own: Vec<ExtrusionLoop> = (theirs.iter())
                            .filter(|line| split(line).is_some())
                            .map(|line| loop_in(line, share))
                            .collect();
                        let into = layer_of(&mut thinner, filament, layers.len(), index);
                        add_island(&mut into.0, own.iter());
                        layer_in(&mut lies, filament, layers.len())[index] = Some(rise);
                    }
                }
                let whole = || {
                    (theirs.iter().zip(laid_in))
                        .filter(|(line, _)| split(line).is_none())
                        .filter_map(|(line, own)| Some((line, (*own)?)))
                };
                let mut filaments: Vec<usize> = Vec::new();
                for (_, filament) in whole() {
                    if !filaments.contains(&filament) {
                        filaments.push(filament);
                    }
                }
                for filament in filaments {
                    let lines = (whole().filter(|(_, own)| *own == filament)).map(|(line, _)| line);
                    if filament == stays {
                        add_island(walls, lines);
                    } else {
                        let own = layer_of(&mut taken, filament, layers.len(), index);
                        add_island(&mut own.0, lines);
                    }
                }
            }
        }
        if taken.is_empty() && thinner.is_empty() {
            continue;
        }
        // A region alone on the plate has the layers themselves.
        if slots.shares.is_empty() {
            slots
                .shares
                .push(layers.iter().map(|layer| layer.regions.clone()).collect());
        }
        let whole = taken
            .into_iter()
            .map(|(filament, laid)| (filament, None, laid, None));
        let thinner = (thinner.into_iter()).map(|((filament, nth), laid)| {
            (filament, Some(nth), laid, lies.remove(&(filament, nth)))
        });
        for (filament, nth, laid, lies) in whole.chain(thinner) {
            slots.keys.push(regions.taken_out(key, filament, nth));
            if let Some(lies) = lies {
                rises.insert(slots.keys.len() - 1, lies);
            }
            slots.used.push(filament);
            slots.shares.push(vec![Vec::new(); layers.len()]);
            slots.surfaces_by.push(vec![Vec::new(); layers.len()]);
            slots.stages.push(slots.stages[slot].clone());
            let (walls, fills) = laid.into_iter().unzip();
            slots.walls_by.push(walls);
            slots.fills_by.push(fills);
        }
    }
    rises
}

fn layer_in(
    lies: &mut BTreeMap<Nth, Vec<Option<Rise>>>,
    filament: Nth,
    count: usize,
) -> &mut Vec<Option<Rise>> {
    lies.entry(filament).or_insert_with(|| vec![None; count])
}

fn layer_of<K: Ord>(
    taken: &mut BTreeMap<K, Taken>,
    filament: K,
    count: usize,
    index: usize,
) -> &mut (edge_perimeter::Perimeters, Vec<ExtrusionPath>) {
    let layers = taken
        .entry(filament)
        .or_insert_with(|| (0..count).map(|_| Default::default()).collect());
    &mut layers[index]
}

fn add_island<'a>(
    walls: &mut edge_perimeter::Perimeters,
    loops: impl Iterator<Item = &'a ExtrusionLoop>,
) {
    let from = walls.loops.len();
    walls.loops.extend(loops.cloned());
    if walls.loops.len() > from {
        walls.islands.push(from..walls.loops.len());
    }
}

/// The role of the surface each of a layer's lines helps to fill: that of what
/// fills a gap in it is the surface's own. None for the lines of the walls,
/// `of_walls` in number.
fn roles_of(of_walls: usize, fills: &[ExtrusionPath], ironing: usize) -> Vec<Option<Role>> {
    let rest = fills.len() - ironing;
    let own = &fills[of_walls.min(rest)..rest];
    (fills.iter().enumerate())
        .map(|(at, path)| match path.role {
            _ if at < of_walls => None,
            Role::GapFill => (own.iter())
                .find(|other| other.part == path.part && other.role != Role::GapFill)
                .map(|other| other.role)
                .or(Some(Role::SolidInfill)),
            role => Some(role),
        })
        .collect()
}

/// How many walls lie outside a line of `role` that is a wall but no loop: one
/// down the middle of a thin part, or what is left of a loop cut at a bridge.
/// None for a line that is no such wall. What is inside the outer wall counts
/// as the one next to it, as in the reference where a wall has no number
/// (GCode.cpp `split_extrusion_collection_for_multi_perimeter_pattern`).
pub(crate) fn open_wall(role: Role) -> Option<usize> {
    match role {
        Role::ExternalPerimeter => Some(0),
        Role::Perimeter => Some(1),
        _ => None,
    }
}

/// The filament of each of a layer's lines. The lines that fill the gaps
/// between walls come first, and are the walls'; those that fill what a
/// surface's own lines leave bare go with that surface.
fn filaments_of(
    features: &Features,
    walls: &edge_perimeter::Perimeters,
    fills: &[ExtrusionPath],
    ironing: &[usize],
) -> Vec<usize> {
    let of_walls = walls.over_air.len() + walls.gap_fill.len();
    let rest = fills.len() - ironing.len();
    (fills.iter().enumerate())
        .map(|(at, path)| {
            if at >= rest {
                return ironing[at - rest];
            }
            if path.is_band() {
                return features.wall;
            }
            if path.role != Role::GapFill || at < of_walls {
                return features.line(path.role);
            }
            let surface = fills[of_walls.min(rest)..rest]
                .iter()
                .find(|other| other.part == path.part && other.role != Role::GapFill);
            features.line(surface.map_or(Role::SolidInfill, |other| other.role))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        (list.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn plate(json: &str) -> Settings {
        Settings::from_json(json).unwrap()
    }

    fn part(
        plate: &Settings,
        object: (Option<usize>, &[(&str, &str)]),
        part: (Option<usize>, &[(&str, &str)]),
    ) -> Features {
        Features::of_part(
            plate,
            (object.0, &pairs(object.1)),
            (part.0, &pairs(part.1)),
        )
    }

    #[test]
    fn a_filament_given_over_a_feature_takes_it_and_a_feature_named_over_it_wins() {
        let plate = plate(r#"{"wall_filament": "2", "outer_wall_filament": "3"}"#);
        // Given no filament, an object prints in the plate's.
        let none = part(&plate, (None, &[]), (None, &[]));
        assert_eq!((none.wall, none.outer_wall(), none.solid), (2, 3, 1));
        // Its own takes every feature.
        assert_eq!(
            part(&plate, (Some(4), &[]), (None, &[])),
            Features::all_in(4)
        );
        // A part's filament leaves what the object names, unless the part
        // names it too, its 0 ("default") included.
        let object = [
            ("sparse_infill_filament", "3"),
            ("top_surface_filament", "2"),
        ];
        let kept = part(&plate, (Some(1), &object), (Some(4), &[]));
        assert_eq!((kept.wall, kept.sparse, kept.solid), (4, 3, 4));
        assert_eq!((kept.top_surface(), kept.bottom_surface()), (2, 4));
        let named = [
            ("sparse_infill_filament", "0"),
            ("top_surface_filament", "0"),
        ];
        assert_eq!(
            part(&plate, (Some(1), &object), (Some(4), &named)),
            Features::all_in(4)
        );
    }

    #[test]
    fn a_height_ranges_filament_is_among_its_settings() {
        let mut features = part(&plate("{}"), (Some(1), &[]), (None, &[]));
        features.lay(
            None,
            &pairs(&[("solid_infill_filament", "3"), ("extruder", "2")]),
        );
        assert_eq!((features.wall, features.sparse, features.solid), (2, 2, 3));
        // 0 is none.
        features.lay(None, &pairs(&[("extruder", "0")]));
        assert_eq!((features.wall, features.solid), (2, 3));
    }

    #[test]
    fn a_filament_the_print_has_not_goes_back_to_the_first_or_what_it_follows() {
        let named = [
            ("sparse_infill_filament", "5"),
            ("solid_infill_filament", "3"),
            ("top_surface_filament", "4"),
        ];
        let features = part(&plate("{}"), (Some(2), &named), (None, &[])).within(3);
        assert_eq!(features.fill(), [1, 3, 2, 2]);
        // The filament a model is given is put right, and said, before this
        // (`crate::missing_filaments`).
        let given = part(&plate("{}"), (Some(5), &[]), (None, &[])).within(3);
        assert_eq!(given, Features::all_in(5));
    }

    #[test]
    fn only_what_is_not_in_the_walls_filament_is_kept_with_a_region() {
        let features = part(
            &plate("{}"),
            (
                Some(2),
                &[("ironing_filament", "3"), ("solid_infill_filament", "2")],
            ),
            (None, &[]),
        );
        let mut overrides = BTreeMap::from([
            ("wall_loops".to_owned(), "3".to_owned()),
            ("top_surface_filament".to_owned(), "1".to_owned()),
        ]);
        features.store(&mut overrides);
        assert_eq!(
            overrides,
            pairs(&[("ironing_filament", "3"), ("wall_loops", "3")])
                .into_iter()
                .collect()
        );
        assert_eq!(Features::of(2, &overrides), features);
    }

    /// PrintRegion.cpp `fill_filament_source`, line by line.
    #[test]
    fn every_line_goes_with_its_feature() {
        let named = [
            ("outer_wall_filament", "2"),
            ("sparse_infill_filament", "3"),
            ("solid_infill_filament", "4"),
            ("top_surface_filament", "5"),
            ("bottom_surface_filament", "6"),
        ];
        let features = part(&plate("{}"), (Some(1), &named), (None, &[]));
        for (role, filament) in [
            (Role::ExternalPerimeter, 2),
            (Role::Perimeter, 1),
            (Role::OverhangPerimeter, 1),
            (Role::GapFill, 1),
            (Role::SparseInfill, 3),
            (Role::SolidInfill, 4),
            (Role::InternalBridge, 4),
            (Role::TopSolidInfill, 5),
            (Role::BottomSurface, 6),
            (Role::BottomOverSupport, 6),
            (Role::BridgeInfill, 6),
        ] {
            assert_eq!(features.line(role), filament, "{role:?}");
        }
        assert_eq!(features.ironing(IronedSurface::Top), 5);
        assert_eq!(features.ironing(IronedSurface::Bottom), 6);
        assert_eq!(features.ironing(IronedSurface::Solid), 4);
        // A part solid throughout: its solid fill is its infill.
        let solid = features.laid_by(&plate(r#"{"sparse_infill_density": "100%"}"#));
        assert_eq!(solid.line(Role::SolidInfill), 3);
        assert_eq!(solid.line(Role::TopSolidInfill), 5);
        let most = features.laid_by(&plate(r#"{"sparse_infill_density": "99%"}"#));
        assert_eq!(most, features);
        // The surfaces follow the outer wall, and ironing a filament of
        // its own over any of them.
        let named = [("outer_wall_filament", "2"), ("ironing_filament", "3")];
        let follow = part(&plate("{}"), (Some(1), &named), (None, &[]));
        assert_eq!(follow.fill(), [1, 1, 2, 2]);
        assert_eq!(follow.ironing(IronedSurface::Solid), 3);
        assert_eq!(follow.used(), [1, 2, 3]);
    }

    #[test]
    fn paint_colours_what_shows_and_leaves_infill_with_a_filament_of_its_own() {
        let named = [("wall_filament", "2"), ("top_surface_filament", "3")];
        let features = part(&plate("{}"), (Some(1), &named), (None, &[]));
        assert_eq!(features.painted(4, false, |_| false), Features::all_in(4));
        let named = [("sparse_infill_filament", "2")];
        let painted =
            part(&plate("{}"), (Some(1), &named), (None, &[])).painted(4, true, |_| false);
        assert_eq!((painted.sparse, painted.used()), (2, vec![2, 4]));
    }

    /// PrintApply.cpp `has_explicit_sparse_infill_filament`, case by case.
    #[test]
    fn a_filament_is_chosen_for_sparse_infill_or_only_come_by() {
        type Of<'a> = (Option<usize>, &'a [(&'a str, &'a str)]);
        let own = |json: &str, object: Of, part: Of| {
            let (above, below) = (pairs(object.1), pairs(part.1));
            Features::own_sparse(&plate(json), (object.0, &above), (part.0, &below))
        };
        const TWO: &str = r#"{"sparse_infill_filament": "2"}"#;
        const ONE: &str = r#"{"sparse_infill_filament": "1", "wall_filament": "2"}"#;
        let one = [("sparse_infill_filament", "1")];
        let back = [("sparse_infill_filament", "0")];
        // The process's holds until a filament is given over it, and its 1
        // is what it has where nobody chose.
        assert!(own(TWO, (None, &[]), (None, &[])));
        assert!(!own(ONE, (None, &[]), (None, &[])));
        assert!(!own(TWO, (Some(1), &[]), (None, &[])));
        assert!(!own(TWO, (None, &[]), (Some(1), &[])));
        // An object's or a part's 1 is a choice, its 0 is none.
        assert!(own("{}", (Some(1), &one), (None, &[])));
        assert!(own("{}", (Some(1), &[]), (None, &one)));
        assert!(!own(TWO, (None, &back), (None, &[])));
        // A part's filament leaves its object's choice, its 0 does not.
        assert!(own("{}", (Some(1), &one), (Some(3), &[])));
        assert!(!own("{}", (Some(1), &one), (Some(3), &back)));
    }

    #[test]
    fn paint_goes_over_an_outer_wall_with_a_filament_of_its_own() {
        let named = [("outer_wall_filament", "2")];
        let process = plate(r#"{"outer_wall_filament": "2"}"#);
        // Named by the part, by its object, or by the process for a part
        // that is given no filament.
        for features in [
            part(&plate("{}"), (Some(1), &[]), (None, &named)),
            part(&plate("{}"), (Some(1), &named), (None, &[])),
            part(&process, (None, &[]), (None, &[])),
            Features::of_plate(&process),
        ] {
            assert_eq!(features.outer_wall(), 2);
            assert_eq!(features.painted(4, false, |_| false), Features::all_in(4));
        }
    }

    #[test]
    fn solid_infill_goes_with_the_sparse_unless_it_is_named() {
        let solid = |json: &str| {
            let mut settings = plate(json);
            solid_follows_sparse(&mut settings);
            // As a project's settings are filled in.
            let mut complete = edge_config::reference_defaults().clone();
            complete.overlay(&settings);
            Features::of_plate(&complete).solid
        };
        assert_eq!(solid(r#"{"sparse_infill_filament": "2"}"#), 2);
        let both = r#"{"sparse_infill_filament": "2", "solid_infill_filament": "3"}"#;
        assert_eq!(solid(both), 3);
        assert_eq!(solid("{}"), 1);
    }

    #[test]
    fn a_project_from_before_surfaces_had_filaments_keeps_its_look() {
        let told = |json: &str, replaced: bool| {
            let mut project = plate(json);
            keep_legacy(&mut project, replaced, &mut []);
            ["top_surface_filament", "bottom_surface_filament"]
                .map(|key| project.text(key).map(str::to_owned))
        };
        let old = r#"{"solid_infill_filament": "3"}"#;
        assert_eq!(
            told(old, false),
            [Some("3".to_owned()), Some("3".to_owned())]
        );
        assert_eq!(told(old, true), [None, None]);
        // One that names them, 0 included, is taken at its word.
        let new = r#"{"solid_infill_filament": "3", "top_surface_filament": "0"}"#;
        assert_eq!(told(new, false), [Some("0".to_owned()), None]);
    }
}
