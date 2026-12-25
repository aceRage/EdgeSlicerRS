//! Resin wells (`resin_well_mode`, `resin_rim_layers`,
//! `resin_rim_wall_loops`): flat areas and recesses that hold poured resin.
//! A port of the reference's ResinWells.cpp.
//!
//! At the end of slicing, object by object, the "lower" modes cut pockets
//! into flat tops and "border" adds a wall round the backdrop. Then the
//! finished outlines are looked through for the voids that hold a liquid
//! ([`air_pockets`]), whether the model had them or they were made here, and
//! what is found is kept by layer ([`Wells`]). From there on a well is a
//! recess like any other; what is laid round it only has its walls counted
//! ([`wall_loops`]), their seams closed ([`Wells::band`]) and its floor made
//! solid ([`solidify`]).

use std::collections::{BTreeMap, BTreeSet};

use edge_3mf::Body;
use edge_clip::{ClipError, Join, Nearby, closing, difference, intersection, offset, opening};
use edge_config::{ConfigError, Settings};
use edge_extrusion::Flow;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use edge_infill::{Surface, SurfaceKind};
use rayon::prelude::*;

use crate::layer_heights::LayerHeights;

pub(crate) mod plate;

/// Half of `TOLERANCE_MM`: differences between outlines up to twice this
/// wide are not steps, and gaps up to twice this wide between parts are
/// closed.
const TOL: Coord = 25_000;
/// The narrowest pool worth cutting, half of it (`MIN_POOL_MM`).
const HALF_POOL: Coord = 400_000;
/// Solid layers that must remain below a lowered top.
const MIN_FLOOR_LAYERS: usize = 3;
/// How deep a well is where its depth is 0.
const DEFAULT_DEPTH: usize = 3;
/// Heights closer than this are one (libslic3r.h).
const EPSILON: f64 = 1e-4;
/// Ten times `EPSILON`.
const HAIR: Coord = 1_000;

const MODE: &str = "resin_well_mode";
const DEPTH: &str = "resin_rim_layers";
const LOOPS: &str = "resin_rim_wall_loops";

/// The settings of resin wells.
#[cfg(test)]
pub(crate) const KEYS: [&str; 3] = [MODE, DEPTH, LOOPS];

/// `ResinWellMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Off,
    /// Only what the model has itself.
    Seal,
    LowerHighest,
    LowerBackdrop,
    LowerAll,
    Border,
}

impl Mode {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "off" => Self::Off,
            "seal" => Self::Seal,
            "lower_highest" => Self::LowerHighest,
            "lower_backdrop" => Self::LowerBackdrop,
            "lower_all" => Self::LowerAll,
            "border" => Self::Border,
            _ => return None,
        })
    }

    pub(crate) fn of(settings: &Settings) -> Result<Self, ConfigError> {
        match settings.text(MODE) {
            Some(name) => Self::named(name).ok_or_else(|| ConfigError::BadValue {
                key: MODE.to_owned(),
                found: name.to_owned(),
                expected: "off, seal, lower_highest, lower_backdrop, lower_all or border",
            }),
            None => Ok(Self::Off),
        }
    }
}

/// What a region asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) mode: Mode,
    /// How many layers a pocket is deep.
    depth: usize,
    /// Its walls along a well (`ResinWells::wall_loops`).
    pub(crate) loops: usize,
}

impl Asked {
    /// `walls` is how many walls the region has elsewhere.
    pub(crate) fn of(settings: &Settings, walls: usize) -> Result<Self, ConfigError> {
        let mode = Mode::of(settings)?;
        let count = |key| -> Result<Option<usize>, ConfigError> {
            Ok((settings.integer(key)?)
                .and_then(|count| usize::try_from(count).ok())
                .filter(|count| *count > 0))
        };
        let (depth, own) = match mode {
            Mode::Off => (None, None),
            _ => (count(DEPTH)?, count(LOOPS)?),
        };
        Ok(Self {
            mode,
            depth: depth.unwrap_or(DEFAULT_DEPTH),
            loops: own.unwrap_or(walls).max(2),
        })
    }

    /// How walls along a well are laid where `walls` are elsewhere: "the
    /// walls keep the resin out of the infill, so none is dropped on a top
    /// layer" (LayerRegion.cpp `generate_perimeters`).
    pub(crate) fn walls_along(
        &self,
        walls: &edge_perimeter::WallSettings,
    ) -> edge_perimeter::WallSettings {
        edge_perimeter::WallSettings {
            wall_loops: self.loops,
            only_one_wall_top: false,
            only_one_wall_bottom: false,
            ..walls.clone()
        }
    }
}

/// What became of the wells one object asks for (`ResinWellsSummary`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResinWells {
    /// A vase has a single wall, and no wells.
    pub vase: bool,
    pub made: usize,
    /// Areas left as they are, by reason.
    pub too_narrow: usize,
    pub sloped: usize,
    pub too_thin: usize,
    pub drained: usize,
    pub not_closed: usize,
    /// Wells made with a limit.
    pub shallower: usize,
    pub thin_walls: usize,
    /// What is off for this object because of its wells.
    pub zaa_off: bool,
    pub curved_tops_off: bool,
    pub offset_layers_off: bool,
}

impl ResinWells {
    fn left_out(&self) -> usize {
        self.too_narrow + self.sloped + self.too_thin + self.drained + self.not_closed
    }

    /// "2 too narrow, 1 sloped top"; empty when nothing was left out.
    fn reasons(&self, tr: &dyn Fn(&str) -> String) -> String {
        let said: Vec<String> = [
            (self.too_narrow, tr("%1% too narrow")),
            (self.sloped, tr("%1% sloped top")),
            (self.too_thin, tr("%1% too thin for a floor")),
            (self.drained, tr("%1% with a hole in the floor")),
            (self.not_closed, tr("%1% not closed all around")),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, text)| crate::warnings::fill(&text, &[&count.to_string()]))
        .collect();
        said.join(", ")
    }

    /// The one line said of the object; none when every area worked and
    /// nothing was changed on the way.
    pub(crate) fn notice(&self, tr: &dyn Fn(&str) -> String) -> Option<String> {
        let fill = |text: &str, count: usize| crate::warnings::fill(text, &[&count.to_string()]);
        if self.vase {
            return Some(tr(
                "Resin wells are off for this object: spiral vase prints a single wall.",
            ));
        }
        // A counterbored hole is no failed well. It is only named where it
        // explains why there is none.
        let own = Self {
            drained: if self.made > 0 { 0 } else { self.drained },
            ..*self
        };
        let off: Vec<String> = [
            (own.zaa_off, tr("Z contouring")),
            (own.curved_tops_off, tr("Curved tops")),
            (own.offset_layers_off, tr("Offset layers")),
        ]
        .into_iter()
        .filter_map(|(off, name)| off.then_some(name))
        .collect();
        let quiet = own.left_out() == 0 && own.shallower == 0 && own.thin_walls == 0;
        if own.made > 0 && quiet && off.is_empty() {
            return None;
        }
        let mut out = if own.left_out() > 0 {
            crate::warnings::fill(
                &tr("Resin wells: %1% made, %2% left out (%3%)."),
                &[
                    &own.made.to_string(),
                    &own.left_out().to_string(),
                    &own.reasons(tr),
                ],
            )
        } else if own.made == 0 {
            tr("Resin wells: none made, no flat top or recess found.")
        } else {
            fill(&tr("Resin wells: %1% made."), own.made)
        };
        if own.shallower > 0 {
            let text = tr("%1% less deep than set, to keep a solid floor.");
            out = format!("{out} {}", fill(&text, own.shallower));
        }
        if own.thin_walls > 0 {
            let text = tr("%1% with a model wall thinner than two lines.");
            out = format!("{out} {}", fill(&text, own.thin_walls));
        }
        if !off.is_empty() {
            let text = tr("Off for this object: %1%.");
            let text = crate::warnings::fill(&text, &[&off.join(", ")]);
            out = format!("{out} {text}");
        }
        Some(out)
    }
}

/// The error of a plate that asks for wells and gets none, in the words of
/// the first object that asks (Print.cpp `check_resin_wells`); none where
/// any object has one, or is a vase.
pub(crate) fn check<'a>(plate: impl IntoIterator<Item = &'a ResinWells>) -> Option<String> {
    let mut first = None;
    for own in plate {
        if own.vase || own.made > 0 {
            return None;
        }
        first = first.or(Some(own));
    }
    Some(match first?.reasons(&|text| text.to_owned()) {
        why if why.is_empty() => "No resin well could be made on this plate: there is no flat top \
                                  or recess for the chosen Resin wells mode. Choose another mode, \
                                  or set Resin wells to Off."
            .to_owned(),
        why => format!(
            "No resin well could be made on this plate ({why}). Choose another mode, or set Resin \
             wells to Off."
        ),
    })
}

fn area_of(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

fn one(region: &ExPolygon) -> &[ExPolygon] {
    std::slice::from_ref(region)
}

/// Whether `regions` hold a spot at least `width` wide.
fn holds_width(regions: &[ExPolygon], width: f64) -> Result<bool, ClipError> {
    Ok(
        !regions.is_empty()
            && !edge_clip::offset_by(regions, -0.5 * width, Join::MITER)?.is_empty(),
    )
}

fn overlap(a: &ExPolygon, b: &[ExPolygon]) -> Result<bool, ClipError> {
    Ok(!b.is_empty() && !edge_clip::intersection_near(one(a), b, HAIR)?.is_empty())
}

/// Every outline and hole of `regions` closed over cracks.
fn closed(regions: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    match regions.is_empty() {
        true => Ok(Vec::new()),
        false => closing(regions, TOL, Join::MITER),
    }
}

/// A void of one layer that is closed all round on that layer.
#[derive(Clone, Debug)]
struct Pocket {
    area: ExPolygon,
    /// Open to the sky, or to a pocket that is.
    open: bool,
    /// Everything below it is closed: it holds liquid.
    tight: bool,
    /// Pockets of one connected void have one body.
    body: usize,
}

impl Pocket {
    fn holds_resin(&self) -> bool {
        self.open && self.tight
    }
}

/// Which of a number of things belong together.
struct Together(Vec<usize>);

impl Together {
    fn find(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    fn unite(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[b] = a;
    }
}

/// The closed voids of every layer of a stack of outlines, the lowest layer
/// first. Pockets connected through the layers share a body when both hold
/// resin or both do not.
fn air_pockets(outlines: &[Vec<ExPolygon>]) -> Result<Vec<Vec<Pocket>>, ClipError> {
    let count = outlines.len();
    // A layer with the outlines of the one below has its pockets too.
    let same: Vec<bool> = (0..=count)
        .map(|at| at > 0 && at < count && outlines[at] == outlines[at - 1])
        .collect();
    let nearby: Vec<Nearby> = outlines.par_iter().map(|own| Nearby::new(own)).collect();
    let mut found: Vec<Vec<Pocket>> = (outlines.par_iter().enumerate())
        .map(|(at, own)| {
            if same[at] || own.iter().all(|region| region.holes.is_empty()) {
                return Ok(Vec::new());
            }
            let mut pockets = Vec::new();
            let filled = edge_clip::union(own.iter().map(|region| &region.contour))?;
            for area in difference(&filled, own)? {
                if !offset(one(&area), -TOL, Join::MITER)?.is_empty() {
                    pockets.push(Pocket {
                        area,
                        open: false,
                        tight: false,
                        body: 0,
                    });
                }
            }
            Ok(pockets)
        })
        .collect::<Result<_, ClipError>>()?;
    for at in 1..count {
        if same[at] {
            found[at] = found[at - 1].clone();
        }
    }
    // Where the air of layer `to` over or under pocket `which` of layer
    // `from` leads: the pockets of that layer it reaches, and whether it also
    // reaches the outside.
    type Reach = (Vec<usize>, bool);
    let reach = |from: usize, which: usize, to: usize| -> Result<Reach, ClipError> {
        if same[from.max(to)] {
            return Ok((vec![which], false));
        }
        let pocket = &found[from][which].area;
        let air = opening(&nearby[to].outside(one(pocket))?, TOL, Join::MITER)?;
        if air.is_empty() {
            return Ok((Vec::new(), false));
        }
        let (mut met, mut shut) = (Vec::new(), Vec::new());
        for (at, other) in found[to].iter().enumerate() {
            if overlap(&other.area, &air)? {
                met.push(at);
                shut.push(other.area.clone());
            }
        }
        let past = opening(&difference(&air, &shut)?, TOL, Join::MITER)?;
        Ok((met, !past.is_empty()))
    };
    let all = |to: &(dyn Fn(usize) -> Option<usize> + Sync)| -> Result<Vec<Vec<Reach>>, ClipError> {
        (0..count)
            .into_par_iter()
            .map(|from| match to(from) {
                Some(to) => (0..found[from].len())
                    .map(|which| reach(from, which, to))
                    .collect(),
                None => Ok(Vec::new()),
            })
            .collect()
    };
    let down = all(&|from| from.checked_sub(1))?;
    let up = all(&|from| Some(from + 1).filter(|to| *to < count))?;

    for at in 1..count {
        for (which, (met, outside)) in down[at].iter().enumerate() {
            let tight = !outside && met.iter().all(|below| found[at - 1][*below].tight);
            found[at][which].tight = tight;
        }
    }
    for at in (0..count).rev() {
        for which in 0..found[at].len() {
            found[at][which].open = at + 1 == count || {
                let (met, outside) = &up[at][which];
                *outside || met.iter().any(|above| found[at + 1][*above].open)
            };
        }
    }
    let mut bodies = Together(Vec::new());
    for pocket in found.iter_mut().flatten() {
        pocket.body = bodies.0.len();
        bodies.0.push(pocket.body);
    }
    for at in 1..count {
        for (which, (met, _)) in down[at].iter().enumerate() {
            let own = &found[at][which];
            for below in met.iter().map(|below| &found[at - 1][*below]) {
                if below.holds_resin() == own.holds_resin() {
                    bodies.unite(below.body, own.body);
                }
            }
        }
    }
    for pocket in found.iter_mut().flatten() {
        pocket.body = bodies.find(pocket.body);
    }
    Ok(found)
}

/// The level top faces of the object `bodies` are parts of, seen from above,
/// by the layer they are the top of. A top that rises by less than half a
/// degree counts: over a whole badge that is less than one layer.
pub(crate) fn level_tops<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    planes: &[f64],
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    let least = 0.5f64.to_radians().cos();
    let planes: Vec<f32> = planes.iter().map(|plane| *plane as f32).collect();
    let mut found: Vec<Vec<ExPolygon>> = vec![Vec::new(); planes.len()];
    let mut add = |triangles: &[[u32; 3]], corner: &dyn Fn(u32) -> ([f64; 3], f64), sign: f64| {
        for face in triangles {
            let [a, b, c] = face.map(corner);
            let side = |to: &([f64; 3], f64)| -> [f64; 3] {
                std::array::from_fn(|axis| to.0[axis] - a.0[axis])
            };
            let (p, q) = (side(&b), side(&c));
            let normal = [
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ];
            let length = normal.iter().map(|part| part * part).sum::<f64>().sqrt();
            if length <= 0.0 || sign * normal[2] < least * length {
                continue;
            }
            // The slicer's own rule and rounding: a top face right on a
            // slicing plane is the top of that slice. The corners of a turned
            // face may lie on both sides of the plane, so a face that close
            // counts for both layers.
            let z = (a.1 + b.1 + c.1) / 3.0;
            let below = |z: f64| planes.partition_point(|plane| *plane <= z as f32);
            let last = below(z + EPSILON);
            let mut points = [a, b, c]
                .map(|corner| Point2::from_mm(corner.0[0], corner.0[1]))
                .to_vec();
            if sign < 0.0 {
                points.reverse();
            }
            for at in below(z - EPSILON).max(1)..=last {
                found[at - 1].push(ExPolygon {
                    contour: Polygon {
                        points: points.clone(),
                    },
                    holes: Vec::new(),
                });
            }
        }
    };
    for body in bodies {
        // The floor of a recess cut by a negative volume is that volume's
        // underside.
        let both = [
            (Some(&body.solid), body.cut.as_ref(), 1.0),
            (body.negative.as_ref(), body.negative_cut.as_ref(), -1.0),
        ];
        for (mesh, cut, sign) in both {
            match (cut, mesh) {
                (Some(cut), _) if cut.exact.len() == cut.mesh.vertices.len() => {
                    let shift = cut.shift.map(edge_geom::unscaled);
                    let corner = |at: u32| {
                        let ([x, y, z], sliced) =
                            (cut.exact[at as usize], cut.mesh.vertices[at as usize]);
                        ([x + shift[0], y + shift[1], z], f64::from(sliced[2]))
                    };
                    add(&cut.mesh.triangles, &corner, sign);
                }
                (_, Some(mesh)) => {
                    let corner = |at: u32| {
                        let own = mesh.vertices[at as usize].map(f64::from);
                        (own, own[2])
                    };
                    add(&mesh.triangles, &corner, sign);
                }
                _ => {}
            }
        }
    }
    (found.par_iter())
        .map(|own| match own.is_empty() {
            true => Ok(Vec::new()),
            false => closing(own, 10_000, Join::MITER),
        })
        .collect()
}

/// How a region's walls are laid on a layer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lines {
    pub(crate) outer: Flow,
    pub(crate) inner: Flow,
    /// Laid by the classic generator, which closes walls in pairs only.
    pub(crate) classic: bool,
}

impl Lines {
    /// The width of a free standing wall of `loops` lines, an outer wall's on
    /// both sides (`ResinWells::wall_width`).
    fn wall_width(&self, loops: usize) -> Coord {
        self.outer.scaled_width()
            + self.outer.scaled_spacing()
            + loops.saturating_sub(2) as Coord * self.inner.scaled_spacing()
    }

    /// That of a wall left or added.
    fn ring_width(&self, loops: usize) -> Coord {
        self.wall_width(loops + if self.classic { loops % 2 } else { 0 })
    }
}

/// A piece of a region on a layer, and which of the region's pieces there it
/// was; none for one the wells made.
pub(crate) type Piece = (ExPolygon, Option<usize>);

/// One object as its wells are made.
pub(crate) struct Object<'a> {
    /// What each of its regions asks for.
    pub(crate) asked: &'a [Asked],
    /// The mode of the object itself. A part or modifier with another one
    /// says what it wants for itself: its own highest top, or that it is to
    /// be kept out.
    pub(crate) mode: Mode,
    /// By region, the one a wall added to it is of: a painted region's is
    /// the region of the part painted, for the part's own filament.
    pub(crate) base: &'a [usize],
    /// How a region lays its walls on a layer.
    pub(crate) lines: &'a (dyn Fn(usize, usize) -> Lines + Sync),
    /// Its level tops ([`level_tops`]).
    pub(crate) level: &'a [Vec<ExPolygon>],
}

/// What is known of an object's wells on one layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Wells {
    /// Its outline, where it holds resin (`Layer::resin_wells`).
    pub(crate) wells: Vec<ExPolygon>,
    /// Where the walls round them lie (`resin_well_band`).
    pub(crate) band: Vec<ExPolygon>,
    /// The floors of those on the layer above (`resin_well_floors`).
    pub(crate) floors: Vec<ExPolygon>,
    /// What is solid under a floor (`resin_well_solid`).
    pub(crate) solid: Vec<ExPolygon>,
}

/// Islands told from others: whether they lie along a well, and which.
type Told<'a> = [(bool, std::borrow::Cow<'a, [ExPolygon]>); 2];

/// `islands`, those along the wells `beside` is of first.
pub(crate) fn told_apart<'a>(
    beside: &Option<Nearby>,
    islands: &'a [ExPolygon],
) -> Result<Told<'a>, ClipError> {
    use std::borrow::Cow;
    let Some(beside) = beside else {
        return Ok([(false, Cow::Borrowed(islands)), (false, Cow::Borrowed(&[]))]);
    };
    let (mut along, mut apart) = (Vec::new(), Vec::new());
    for island in islands {
        match beside.within(one(island))?.is_empty() {
            true => apart.push(island.clone()),
            false => along.push(island.clone()),
        }
    }
    Ok([(true, Cow::Owned(along)), (false, Cow::Owned(apart))])
}

impl Wells {
    /// What lies up to `TOLERANCE_MM` round the wells.
    pub(crate) fn beside(&self) -> Result<Nearby, ClipError> {
        Ok(Nearby::new(&offset(&self.wells, 2 * TOL, Join::MITER)?))
    }

    pub(crate) fn extend(&mut self, other: &Self) {
        self.wells.extend_from_slice(&other.wells);
        self.band.extend_from_slice(&other.band);
        self.floors.extend_from_slice(&other.floors);
        self.solid.extend_from_slice(&other.solid);
    }
}

/// What was made of an object.
#[derive(Debug, Default)]
pub(crate) struct Made {
    pub(crate) summary: ResinWells,
    /// What was cut out of each layer and what was added to it; empty where
    /// it is as it was.
    pub(crate) cut: Vec<Vec<ExPolygon>>,
    pub(crate) added: Vec<Vec<ExPolygon>>,
    pub(crate) layers: Vec<Wells>,
}

/// Cuts `cut` out of a region's pieces, or joins `add` to them. A piece
/// neither touches stays as it is.
fn change(pieces: &mut Vec<Piece>, cut: &Nearby, add: &[ExPolygon]) -> Result<(), ClipError> {
    let beside = match add.is_empty() {
        true => Nearby::default(),
        false => Nearby::new(&offset(add, 10_000, Join::MITER)?),
    };
    let (mut kept, mut changed) = (Vec::new(), Vec::new());
    for piece in std::mem::take(pieces) {
        let own = one(&piece.0);
        if !cut.is_empty() && !cut.within(own)?.is_empty() {
            for rest in cut.outside(own)? {
                // No hair lines where the pocket's edge runs along the
                // outline.
                if !offset(one(&rest), -TOL, Join::MITER)?.is_empty() {
                    changed.push(rest);
                }
            }
        } else if !beside.is_empty() && !beside.within(own)?.is_empty() {
            changed.push(piece.0);
        } else {
            kept.push(piece);
        }
    }
    if !add.is_empty() {
        changed.extend_from_slice(add);
        changed = closing(&changed, HAIR, Join::MITER)?;
    }
    pieces.extend(changed.into_iter().map(|piece| (piece, None)));
    pieces.extend(kept);
    Ok(())
}

/// Regions with the same settings make wells together, so the borders
/// between parts and colours do not matter.
struct Group {
    mode: Mode,
    depth: usize,
    loops: usize,
    /// None for the object; else the region of a part that asks for itself.
    scope: Option<usize>,
    regions: Vec<usize>,
}

/// A level top, and whether it is the floor of a recess the model has.
struct Top {
    layer: usize,
    group: usize,
    area: ExPolygon,
    recess: bool,
}

/// The outline less its walls, and less the edge of the floor, for a pocket
/// of some depth: the same for all tops of a layer that belong together.
struct Room {
    walls: Nearby,
    floor: Option<Nearby>,
}

/// Makes the wells of an object (`PrintObject::make_resin_wells`). `shares`
/// has its regions' pieces by region and layer, and has them as they are
/// after.
pub(crate) fn make(object: &Object, shares: &mut [Vec<Vec<Piece>>]) -> Result<Made, ClipError> {
    let count = shares.first().map_or(0, Vec::len);
    let active: Vec<usize> = (0..shares.len())
        .filter(|region| object.asked[*region].mode != Mode::Off)
        .collect();
    let mut made = Made {
        summary: ResinWells::default(),
        cut: vec![Vec::new(); count],
        added: vec![Vec::new(); count],
        layers: vec![Wells::default(); count],
    };
    if active.is_empty() || count == 0 {
        return Ok(made);
    }
    let summary = &mut made.summary;

    // What of some regions there is on a layer, in one.
    let slices_of = |shares: &[Vec<Vec<Piece>>], regions: &[usize], layer: usize| {
        let all: Vec<ExPolygon> = (regions.iter())
            .flat_map(|region| shares[*region][layer].iter().map(|(area, _)| area.clone()))
            .collect();
        closed(&all)
    };
    let everything: Vec<usize> = (0..shares.len()).collect();
    // The outlines, all parts together: parts that touch are one shape.
    let mut outline: Vec<Vec<ExPolygon>> = (0..count)
        .into_par_iter()
        .map(|layer| slices_of(shares, &everything, layer))
        .collect::<Result<_, _>>()?;
    let line_width = |shares: &[Vec<Vec<Piece>>], layer: usize| -> Coord {
        (0..shares.len())
            .filter(|region| !shares[*region][layer].is_empty())
            .map(|region| (object.lines)(region, layer).outer.scaled_width())
            .max()
            .unwrap_or(0)
    };
    let ring_width = |regions: &[usize], layer: usize| -> Coord {
        (regions.iter())
            .map(|region| (object.lines)(*region, layer).ring_width(object.asked[*region].loops))
            .max()
            .unwrap_or(0)
    };

    // The recesses the model has itself.
    let mut air = air_pockets(&outline)?;
    let resin_areas = |air: &[Vec<Pocket>], layer: usize| -> Vec<ExPolygon> {
        (air.get(layer).into_iter().flatten())
            .filter(|pocket| pocket.holds_resin())
            .map(|pocket| pocket.area.clone())
            .collect()
    };
    let near_level: Vec<Nearby> = object.level.iter().map(|tops| Nearby::new(tops)).collect();
    // Whether most of `area` is a level top on a layer. Anything else is one
    // step of a slope.
    let is_level = |area: &ExPolygon, layer: usize| -> Result<bool, ClipError> {
        let Some(level) = near_level.get(layer).filter(|level| !level.is_empty()) else {
            return Ok(false);
        };
        Ok(area_of(&level.within(one(area))?) > 0.5 * area.area_mm2())
    };

    let mut groups: Vec<Group> = Vec::new();
    for region in &active {
        let asked = &object.asked[*region];
        let group = match asked.mode {
            Mode::Seal => continue,
            // One border goes round all parts that ask for one.
            Mode::Border => Group {
                mode: Mode::Border,
                depth: 0,
                loops: 0,
                scope: None,
                regions: Vec::new(),
            },
            mode => Group {
                mode,
                depth: asked.depth,
                loops: asked.loops,
                scope: (mode != object.mode).then(|| object.base[*region]),
                regions: Vec::new(),
            },
        };
        let alike = |own: &Group| {
            (own.mode, own.depth, own.loops, own.scope)
                == (group.mode, group.depth, group.loops, group.scope)
        };
        let at = groups.iter().position(alike).unwrap_or_else(|| {
            groups.push(group);
            groups.len() - 1
        });
        groups[at].regions.push(*region);
    }
    let seals = (active.iter()).any(|region| object.asked[*region].mode == Mode::Seal);

    let mut cuts: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    // By region.
    let mut adds: Vec<BTreeMap<usize, Vec<ExPolygon>>> = vec![BTreeMap::new(); count];
    // Pools that must hold resin in the end, and the layer to look at.
    let mut wanted_pools: Vec<(usize, Vec<ExPolygon>)> = Vec::new();

    if !groups.is_empty() {
        // What stands above each layer. A top below it is out of reach for a
        // syringe and is left alone.
        let mut cover: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
        for layer in (0..count - 1).rev() {
            cover[layer] = if layer + 2 < count && outline[layer + 1] == outline[layer + 2] {
                cover[layer + 1].clone()
            } else {
                let all = [&cover[layer + 1][..], &outline[layer + 1][..]].concat();
                edge_clip::simplify(&edge_clip::union_ex(&all)?, scaled(0.002))?
            };
        }

        type Seen = (Vec<Top>, Vec<(usize, usize, ExPolygon)>);
        let seen: Vec<(Vec<ExPolygon>, Seen)> = (0..count)
            .into_par_iter()
            .map(|layer| {
                let exposed = opening(
                    &difference(&outline[layer], &cover[layer])?,
                    TOL,
                    Join::MITER,
                )?;
                let (mut tops, mut sloped) = (Vec::new(), Vec::new());
                if exposed.is_empty() {
                    return Ok((exposed, (tops, sloped)));
                }
                let pools = Nearby::new(&resin_areas(&air, layer + 1));
                for (at, group) in groups.iter().enumerate() {
                    let own = slices_of(shares, &group.regions, layer)?;
                    if own.is_empty() {
                        continue;
                    }
                    let open = opening(&intersection(&exposed, &own)?, TOL, Join::MITER)?;
                    for area in open {
                        if offset(one(&area), -scaled(0.1), Join::MITER)?.is_empty() {
                            continue;
                        }
                        let recess = !pools.is_empty()
                            && area_of(&pools.within(one(&area))?) > 0.5 * area.area_mm2();
                        if is_level(&area, layer)? {
                            tops.push(Top {
                                layer,
                                group: at,
                                area,
                                recess,
                            });
                        } else if !recess {
                            sloped.push((at, layer, area));
                        }
                    }
                }
                Ok((exposed, (tops, sloped)))
            })
            .collect::<Result<_, ClipError>>()?;
        let (exposed, seen): (Vec<_>, Vec<Seen>) = seen.into_iter().unzip();
        let (tops, sloped): (Vec<_>, Vec<_>) = seen.into_iter().unzip();
        let tops: Vec<Top> = tops.into_iter().flatten().collect();
        let sloped: Vec<_> = sloped.into_iter().flatten().collect();

        // The highest level top of the object, or of the part that asks for
        // itself.
        let mut highest: BTreeMap<Option<usize>, usize> = BTreeMap::new();
        for top in &tops {
            let own = highest.entry(groups[top.group].scope).or_default();
            *own = top.layer.max(*own);
        }
        let wanted = |top: &Top| match groups[top.group].mode {
            Mode::LowerHighest => highest.get(&groups[top.group].scope) == Some(&top.layer),
            Mode::LowerAll => true,
            // Below the object's own top, whatever part is asked about.
            Mode::LowerBackdrop | Mode::Border => top.layer + 1 < count,
            Mode::Off | Mode::Seal => false,
        };

        // Lower: a pocket in the top, with a wall along the outside and
        // holes. Whatever stands on the top stays.
        let mut rooms: BTreeMap<(usize, usize), Room> = BTreeMap::new();
        let mut rooms_layer = count;
        for top in &tops {
            let group = &groups[top.group];
            if group.mode == Mode::Border || !wanted(top) {
                continue;
            }
            // A recess of the model is not cut deeper. The inside of a letter
            // O standing on a backdrop is lowered with it.
            let beside_one = || {
                tops.iter().any(|other| {
                    !other.recess && other.layer == top.layer && other.group == top.group
                })
            };
            if top.recess && !beside_one() {
                continue;
            }
            if rooms_layer != top.layer {
                rooms.clear();
                rooms_layer = top.layer;
            }
            let mut pocket_of = |depth: usize, with_floor: bool| {
                let bottom = top.layer + 1 - depth;
                let room = match rooms.entry((top.group, depth)) {
                    std::collections::btree_map::Entry::Occupied(own) => own.into_mut(),
                    std::collections::btree_map::Entry::Vacant(own) => {
                        let mut wall = ring_width(&group.regions, top.layer);
                        let mut whole = outline[top.layer].clone();
                        for layer in bottom..top.layer {
                            if outline[layer] != outline[layer + 1] {
                                whole = intersection(&whole, &outline[layer])?;
                            }
                            wall = wall.max(ring_width(&group.regions, layer));
                        }
                        own.insert(Room {
                            walls: Nearby::new(&offset(&whole, -wall, Join::MITER)?),
                            floor: None,
                        })
                    }
                };
                if with_floor && room.floor.is_none() {
                    let mut floor = outline[bottom - 1].clone();
                    for down in 2..=MIN_FLOOR_LAYERS {
                        if outline[bottom - down] != outline[bottom - down + 1] {
                            floor = intersection(&floor, &outline[bottom - down])?;
                        }
                    }
                    let edge = line_width(shares, top.layer);
                    room.floor = Some(Nearby::new(&offset(&floor, -edge, Join::MITER)?));
                }
                let mut pocket = room.walls.within(one(&top.area))?;
                if let Some(floor) = room.floor.as_ref().filter(|_| with_floor)
                    && !pocket.is_empty()
                {
                    pocket = floor.within(&pocket)?;
                }
                match pocket.is_empty() {
                    true => Ok::<_, ClipError>(pocket),
                    false => opening(&pocket, HALF_POOL, Join::MITER),
                }
            };
            let full = area_of(&pocket_of(1, false)?);
            if full <= 0.0 {
                summary.too_narrow += usize::from(!top.recess);
                continue;
            }
            let (mut depth, mut pocket, mut best) = (0, Vec::new(), 0.0);
            let deepest = group
                .depth
                .min((top.layer + 1).saturating_sub(MIN_FLOOR_LAYERS));
            for down in (1..=deepest).rev() {
                if best >= 0.9 * full {
                    break;
                }
                let candidate = pocket_of(down, true)?;
                let area = area_of(&candidate);
                if area > best {
                    (depth, pocket, best) = (down, candidate, area);
                }
            }
            if depth == 0 {
                summary.too_thin += usize::from(!top.recess);
                continue;
            }
            summary.shallower += usize::from(depth < group.depth);
            for cut in &mut cuts[top.layer + 1 - depth..=top.layer] {
                cut.extend_from_slice(&pocket);
            }
            wanted_pools.push((top.layer, pocket));
        }

        // Border: a wall on the outer outline and round through-holes, from
        // the backdrop up to the object's top.
        if let Some(group) = groups.iter().position(|group| group.mode == Mode::Border) {
            let regions = &groups[group].regions;
            let mut stands: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
            let mut any_wanted = false;
            for top in tops.iter().filter(|top| top.group == group) {
                if !wanted(top) || top.recess {
                    continue;
                }
                any_wanted = true;
                let width = ring_width(regions, top.layer);
                if holds_width(one(&top.area), width as f64)? {
                    stands.entry(top.layer).or_default().push(top.area.clone());
                }
            }
            if tops.iter().any(|top| top.group == group) {
                border(
                    object,
                    &Bordered {
                        shares,
                        regions,
                        outline: &outline,
                        exposed: &exposed,
                        stands,
                        any_wanted,
                        wall: (0..count)
                            .map(|layer| ring_width(regions, (layer + 1).min(count - 1)))
                            .max()
                            .unwrap_or(0),
                    },
                    &|layer| resin_areas(&air, layer),
                    &|regions, layer| slices_of(shares, regions, layer),
                    summary,
                    &mut adds,
                    &mut wanted_pools,
                )?;
            }
        }

        // Slopes wide enough to have been a well, had they been level.
        for (at, group) in groups.iter().enumerate() {
            if group.mode == Mode::Border {
                continue;
            }
            let highest = highest.get(&group.scope);
            let all: Vec<ExPolygon> = (sloped.iter())
                .filter(|(own, layer, _)| {
                    *own == at
                        && (group.mode != Mode::LowerHighest
                            || highest.is_none_or(|highest| layer > highest))
                })
                .map(|(_, _, area)| area.clone())
                .collect();
            if !all.is_empty() {
                let wide = ring_width(&group.regions, count - 1) + HALF_POOL;
                summary.sloped += opening(&closed(&all)?, wide, Join::MITER)?.len();
            }
        }
    }

    // Change the slices.
    let mut changed = false;
    for layer in 0..count {
        if cuts[layer].is_empty() && adds[layer].is_empty() {
            continue;
        }
        changed = true;
        let near = Nearby::new(&cuts[layer]);
        for (region, own) in shares.iter_mut().enumerate() {
            let add = match adds[layer].get(&region) {
                Some(add) => edge_clip::union_ex(add)?,
                None => Vec::new(),
            };
            if !near.is_empty() || !add.is_empty() {
                change(&mut own[layer], &near, &add)?;
            }
        }
        outline[layer] = slices_of(shares, &everything, layer)?;
        made.added[layer] = std::mem::take(&mut adds[layer])
            .into_values()
            .flatten()
            .collect();
    }
    made.cut = cuts;
    if changed {
        air = air_pockets(&outline)?;
    }

    // What holds resin now, whether the model had it or it was made here.
    #[derive(Default)]
    struct Void {
        resin: bool,
        asked: bool,
        wide: bool,
        thin_wall: bool,
        floor: bool,
    }
    let shares: &[Vec<Vec<Piece>>] = shares;
    let mut bodies: BTreeMap<usize, Void> = BTreeMap::new();
    let all_active = active.len() == shares.len();
    for layer in 1..count {
        if air[layer].is_empty() {
            continue;
        }
        let line = line_width(shares, layer);
        let of_active = |layer: usize| match all_active {
            true => Ok(Nearby::default()),
            false => slices_of(shares, &active, layer).map(|own| Nearby::new(&own)),
        };
        let (here, beneath) = (of_active(layer)?, of_active(layer - 1)?);
        let pools = Nearby::new(&resin_areas(&air, layer));
        let speck = 0.01 * edge_geom::unscaled(line).powi(2);
        let (own, below) = (
            Nearby::new(&outline[layer]),
            Nearby::new(&outline[layer - 1]),
        );
        for pocket in air[layer].iter().filter(|pocket| pocket.open) {
            let body = bodies.entry(pocket.body).or_default();
            let area = one(&pocket.area);
            body.resin = pocket.holds_resin();
            body.asked = body.asked
                || all_active
                || area_of(&here.within(&offset(area, line, Join::MITER)?)?) > speck
                || area_of(&beneath.within(area)?) > speck;
            let wide = holds_width(area, (0.98 * line as f64).trunc())?;
            body.wide |= wide;
            if !wide {
                continue;
            }
            if body.resin {
                if !body.thin_wall {
                    let wall = (object.lines)(active[0], layer).wall_width(2);
                    let around = edge_clip::offset_by(area, 0.9 * wall as f64, Join::MITER)?;
                    let past = own.outside(&around)?;
                    body.thin_wall = !past.is_empty()
                        && !opening(&pools.outside(&past)?, TOL, Join::MITER)?.is_empty();
                }
            } else if !body.floor {
                // A recess with a hole in its floor, not just a hole.
                for floor in opening(&below.within(area)?, line / 2, Join::MITER)? {
                    body.floor |= is_level(&floor, layer - 1)?;
                }
            }
        }
    }
    for body in bodies.values().filter(|body| body.asked) {
        if !body.resin {
            summary.drained += usize::from(body.floor);
        } else if body.wide {
            summary.made += 1;
            summary.thin_walls += usize::from(body.thin_wall);
        } else if seals {
            summary.too_narrow += 1;
        }
    }

    for layer in 1..count {
        let wide = 0.98 * line_width(shares, layer) as f64;
        let mut wells = Vec::new();
        for pocket in air[layer].iter().filter(|pocket| pocket.holds_resin()) {
            if bodies.get(&pocket.body).is_some_and(|body| body.asked)
                && holds_width(one(&pocket.area), wide.trunc())?
            {
                wells.push(pocket.area.clone());
            }
        }
        if wells.is_empty() {
            continue;
        }
        let regions: Vec<usize> = (0..shares.len())
            .filter(|region| !shares[*region][layer].is_empty())
            .collect();
        let reach = ring_width(&regions, layer) + 2 * TOL;
        let floors = opening(
            &intersection(&wells, &outline[layer - 1])?,
            TOL,
            Join::MITER,
        )?;
        made.layers[layer - 1].floors.extend(floors);
        made.layers[layer].band = offset(&wells, reach, Join::MITER)?;
        made.layers[layer].wells = wells;
    }
    for (layer, pool) in &wanted_pools {
        let near = Nearby::new(&made.layers[*layer].wells);
        summary.not_closed += usize::from(area_of(&near.within(pool)?) < 0.5 * area_of(pool));
    }
    Ok(made)
}

/// What a border is made from.
struct Bordered<'a> {
    shares: &'a [Vec<Vec<Piece>>],
    /// The regions that ask for one.
    regions: &'a [usize],
    outline: &'a [Vec<ExPolygon>],
    /// What of each layer nothing stands on.
    exposed: &'a [Vec<ExPolygon>],
    /// The backdrops, by layer.
    stands: BTreeMap<usize, Vec<ExPolygon>>,
    /// Whether there is any, however narrow.
    any_wanted: bool,
    /// How wide the wall is.
    wall: Coord,
}

type AreasOf<'a> = dyn Fn(usize) -> Vec<ExPolygon> + 'a;
type SlicesOf<'a> = dyn Fn(&[usize], usize) -> Result<Vec<ExPolygon>, ClipError> + 'a;

/// Adds a border's walls to `adds`, by layer and region.
fn border(
    object: &Object,
    from: &Bordered,
    resin_areas: &AreasOf,
    slices_of: &SlicesOf,
    summary: &mut ResinWells,
    adds: &mut [BTreeMap<usize, Vec<ExPolygon>>],
    wanted_pools: &mut Vec<(usize, Vec<ExPolygon>)>,
) -> Result<(), ClipError> {
    let (count, wall, outline) = (from.outline.len(), from.wall, from.outline);
    let kept_out: Vec<usize> = (0..from.shares.len())
        .filter(|region| {
            let mode = object.asked[*region].mode;
            !matches!(mode, Mode::Border | Mode::Seal)
                && (mode != Mode::Off || object.mode != Mode::Off)
        })
        .collect();

    // The footprint the wall goes round: the shapes the backdrops are the
    // tops of, with everything on them.
    let (mut parts, mut dry, mut backdrops) = (Vec::new(), Vec::new(), Vec::new());
    for (layer, here) in &from.stands {
        // Recesses the model has are part of the pool, not holes.
        let mut islands = outline[*layer].clone();
        islands.extend(resin_areas(*layer));
        for island in closed(&islands)? {
            if !overlap(&island, here)? {
                continue;
            }
            // Tops on the same level that did not ask: a part or modifier set
            // to something else stays dry, and so does a part along the edge.
            // A flush inlay in the middle is flooded with the rest.
            let keep = slices_of(&kept_out, *layer)?;
            let open = intersection(one(&island), &from.exposed[*layer])?;
            let others = difference(&open, &slices_of(from.regions, *layer)?)?;
            for other in opening(&others, scaled(0.1), Join::MITER)? {
                let apart = !keep.is_empty()
                    && area_of(&intersection(one(&other), &keep)?) > 0.5 * other.area_mm2();
                if apart
                    || !difference(&offset(one(&other), wall, Join::MITER)?, one(&island))?
                        .is_empty()
                {
                    dry.push(other);
                }
            }
            parts.push(island);
        }
        backdrops.extend_from_slice(here);
    }
    let mut footprint = Vec::new();
    if parts.is_empty() {
        summary.too_narrow += usize::from(from.any_wanted);
    } else {
        let whole = difference(&edge_clip::union_ex(&parts)?, &dry)?;
        for part in closed(&whole)? {
            let within = intersection(&offset(one(&part), -wall, Join::MITER)?, &backdrops)?;
            let pool = opening(&within, HALF_POOL, Join::MITER)?;
            if pool.is_empty() {
                summary.too_narrow += usize::from(overlap(&part, &backdrops)?);
                continue;
            }
            // Judged where the pool is filled to: on the object's last layer.
            let open = difference(&pool, &outline[count - 1])?;
            let surface = opening(&open, HALF_POOL, Join::MITER)?;
            if !surface.is_empty() {
                wanted_pools.push((count - 1, surface));
            }
            footprint.push(part);
        }
    }
    let (Some(bottom), Some(first)) = (from.stands.keys().next(), from.regions.first()) else {
        return Ok(());
    };
    if footprint.is_empty() {
        return Ok(());
    }
    let band = difference(&footprint, &offset(&footprint, -wall, Join::MITER)?)?;
    let mut below = outline[*bottom].clone();
    for layer in bottom + 1..count {
        // It stands on what is below: the backdrop, then itself, or a part
        // that ends lower than the object.
        let within = difference(&intersection(&band, &below)?, &outline[layer])?;
        let mut rest = opening(&within, TOL, Join::MITER)?;
        below.clone_from(&outline[layer]);
        if rest.is_empty() {
            continue;
        }
        below.extend_from_slice(&rest);
        below = closed(&below)?;
        let mut last = object.base[*first];
        let mut here: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
        for (region, own) in from.shares.iter().enumerate() {
            if rest.is_empty() {
                break;
            }
            let mut source: Vec<ExPolygon> = own[layer - 1]
                .iter()
                .map(|(area, _)| area.clone())
                .collect();
            source.extend(adds[layer - 1].get(&region).into_iter().flatten().cloned());
            if source.is_empty() {
                continue;
            }
            let reached = offset(&edge_clip::union_ex(&source)?, scaled(0.03), Join::MITER)?;
            let take = intersection(&rest, &reached)?;
            if take.is_empty() {
                continue;
            }
            rest = difference(&rest, &reached)?;
            last = object.base[region];
            here.entry(last).or_default().extend(take);
        }
        if !rest.is_empty() {
            here.entry(last).or_default().extend(rest);
        }
        adds[layer] = here;
    }
    Ok(())
}

/// How thick a region's top shell is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TopShell {
    pub(crate) layers: usize,
    pub(crate) thickness: f64,
}

impl TopShell {
    pub(crate) fn of(infill: &edge_infill::InfillSettings) -> Self {
        Self {
            layers: infill.top_shell_layers,
            thickness: infill.top_shell_thickness,
        }
    }
}

/// Makes everything between a well's floor and the top shell's thickness
/// below it solid, whatever the shell settings say
/// (`PrintObject::solidify_resin_well_floors`), and notes where it did.
/// `surfaces` has every region's by region and layer; `regions` are those of
/// the object, with their top shells.
pub(crate) fn solidify(
    wells: &mut [Wells],
    regions: &[(usize, TopShell)],
    surfaces: &mut [Vec<Vec<Surface>>],
    heights: &LayerHeights,
) -> Result<(), ClipError> {
    let retype = |surfaces: &mut Vec<Surface>,
                  area: &Nearby,
                  from: &[SurfaceKind],
                  to: SurfaceKind|
     -> Result<(), ClipError> {
        let mut out = Vec::with_capacity(surfaces.len());
        for surface in std::mem::take(surfaces) {
            let within = match from.contains(&surface.kind) {
                true => opening(&area.within(one(&surface.area))?, 2 * TOL, Join::MITER)?,
                false => Vec::new(),
            };
            if within.is_empty() {
                out.push(surface);
                continue;
            }
            for rest in difference(one(&surface.area), &within)? {
                out.push(Surface {
                    area: rest,
                    ..surface.clone()
                });
            }
            out.extend(within.into_iter().map(|area| Surface {
                kind: to,
                area,
                ..surface.clone()
            }));
        }
        *surfaces = out;
        Ok(())
    };
    for floor in 0..wells.len().saturating_sub(1) {
        if wells[floor].floors.is_empty() {
            continue;
        }
        let floors = Nearby::new(&wells[floor].floors);
        // The walls round the well stand on solid layers too.
        let footing = edge_clip::union_ex(&wells[floor + 1].band)?;
        let near = Nearby::new(&footing);
        for layer in (0..=floor).rev() {
            let mut any = false;
            for (region, shell) in regions {
                if floor - layer >= shell.layers.max(MIN_FLOOR_LAYERS)
                    && heights.top_of(floor) - heights.top_of(layer) >= shell.thickness - EPSILON
                {
                    continue;
                }
                any = true;
                let own = &mut surfaces[*region][layer];
                if layer == floor {
                    let from = [SurfaceKind::Sparse, SurfaceKind::InternalSolid];
                    retype(own, &floors, &from, SurfaceKind::Top)?;
                }
                retype(
                    own,
                    &near,
                    &[SurfaceKind::Sparse],
                    SurfaceKind::InternalSolid,
                )?;
            }
            if !any {
                break;
            }
            wells[layer].solid.extend_from_slice(&footing);
        }
    }
    Ok(())
}

/// The regions painted ones are painted over, by the painted one's key.
pub(crate) type PaintedOver = BTreeMap<usize, usize>;

/// The keys of parts a border's wall may be of though all of them is painted
/// over: those `painted` has under a region among `keys`.
pub(crate) fn hidden(keys: &[usize], painted: &PaintedOver) -> BTreeSet<usize> {
    (keys.iter())
        .filter_map(|key| painted.get(key).copied())
        .filter(|key| !keys.contains(key))
        .collect()
}
