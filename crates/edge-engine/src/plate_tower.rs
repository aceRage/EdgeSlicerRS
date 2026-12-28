//! A plate's own prime tower: how big it is reckoned to be and where it
//! stands before anything is laid (Print.cpp `estimate_plate_wipe_tower_footprint`,
//! PartPlate.cpp `estimate_wipe_tower_footprint`,
//! `estimate_wipe_tower_polygon` and `settle_wipe_tower`), for the slice,
//! which starts from it, and for the plate it is drawn on before
//! ([`plate_tower`]): there is one reckoning for both.

use std::collections::BTreeSet;

use edge_config::Settings;
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_mesh::Mesh;
use edge_tower::{Ground, Ladder, Moved, Size, TowerSettings};

use crate::layering::Mixed;
use crate::pipeline::{groups_onto_nozzles, has_supports, tower_ladder, tower_obstacles};
use crate::{Failure, Job, Sliced};

/// The prime tower of a plate where it stands on it, in mm from the plate's
/// corner.
#[derive(Clone, Debug)]
pub struct PlateTower {
    /// Its corner, which `wipe_tower_x` and `wipe_tower_y` say and which it
    /// is turned about.
    pub corner: [f64; 2],
    /// Where the plate has it, when it no longer fits there and is printed
    /// at `corner`, and whether it had to go onto an object.
    pub moved_from: Option<[f64; 2]>,
    pub onto_objects: bool,
    /// Whether it stands on ground the printer keeps clear: the slice refuses
    /// the plate then.
    pub on_excluded: bool,
    /// Whether it stands in an object's outline. The slice does not refuse
    /// it for that, as it may be the hollow of one, but for paths that cross.
    pub in_objects: bool,
    /// Where its corner may be put by hand; none for one that is laid.
    pub room: Option<edge_tower::Room>,
    /// Where that size starts from the corner before it is turned: ribs stand
    /// out in front of it and to its left.
    pub offset: [f64; 2],
    /// How big it is before it is turned, its brim and a cone round it
    /// apart, and how far those reach beyond it.
    pub width: f64,
    pub depth: f64,
    pub brim: f64,
    pub height: f64,
    /// How far it is turned about its corner, in degrees.
    pub turned: f64,
    /// Whether it can be turned: Bambu's own kind stands square (PartPlate.cpp
    /// `wipe_tower_rotation_supported`). False for one that is laid.
    pub turns: bool,
    /// The ground it takes, brim and all.
    pub ground: Vec<[f64; 2]>,
    /// Its walls from the bed up: a cone's grow narrower.
    pub slabs: Vec<Slab>,
    /// The filaments that go through it, from 1.
    pub filaments: Vec<usize>,
}

impl PlateTower {
    /// The box round the ground it takes, as a nozzle's reach is asked of
    /// it (`Size::bounds`).
    pub(crate) fn bounds(&self) -> [f64; 4] {
        (self.ground.iter()).fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
        )
    }

    /// The middle of what it covers without its brim, on the plate: what it is
    /// turned about by hand.
    pub fn middle(&self) -> [f64; 2] {
        let [x, y] = self.to_middle();
        [self.corner[0] + x, self.corner[1] + y]
    }

    /// Where its corner is, turned as it is, when its middle is at `middle`.
    pub fn corner_about(&self, middle: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.to_middle();
        [middle[0] - x, middle[1] - y]
    }

    fn to_middle(&self) -> [f64; 2] {
        let (sin, cos) = self.turned.to_radians().sin_cos();
        let [x, y] = [
            self.offset[0] + self.width / 2.0,
            self.offset[1] + self.depth / 2.0,
        ];
        [x * cos - y * sin, x * sin + y * cos]
    }
}

/// A part of a tower with one outline from its bottom to its top, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Slab {
    pub bottom: f64,
    pub top: f64,
    pub outline: Vec<[f64; 2]>,
}

/// In how many steps a cone is shown, and how many of a laid tower's lowest
/// layers are each looked at.
const STEPS: usize = 12;
const BRIM_LAYERS: usize = 10;

/// The prime tower the plate of `job` will have, as the slice will place it
/// before it lays it; none for a plate that gets none.
pub fn plate_tower(job: Job) -> Result<Option<PlateTower>, Failure> {
    crate::pipeline::tower_before_slicing(job)
}

/// What a tower's place and size before slicing go by.
pub(crate) struct Plate<'a> {
    /// The settings the plate is sliced with.
    pub settings: &'a Settings,
    pub bed: Option<[f64; 4]>,
    pub bambu: bool,
    /// The filaments printed in, from 1.
    pub filaments: &'a [usize],
    pub layer_height: f64,
    /// The first layer's height, and the one the project states, before a
    /// nozzle's raises it.
    pub first_layer_height: f64,
    pub stated_first_layer_height: f64,
    /// How high the print is, in mm.
    pub height: f64,
    /// Objects of different layer heights ([`crate::layering`]).
    pub mixed: Option<&'a Mixed>,
    /// Whether it is printed layer by layer, and has G-code of the person's
    /// own at some height.
    pub by_layer: bool,
    pub codes: bool,
    pub objects: &'a [Mesh],
    pub bodies: &'a [edge_3mf::Body],
    pub own: &'a [crate::OwnObject],
    pub labels: &'a [crate::InstanceLabel],
}

/// How the tower is reckoned where objects of different layer heights share
/// it.
pub(crate) struct Reckoned {
    pub ladder: Ladder,
    /// The thinnest layer the tower has.
    pub finest_layer: f64,
    /// [`Ground::purge_factor`].
    pub purge_factor: f64,
    /// Whether layers of different objects may be printed in one pass.
    pub may_share: bool,
    /// The size with no pass shared, which the objects keep clear of.
    pub apart: Option<Size>,
}

/// The settings a tower for filaments `tools` (from 1) is laid with where
/// they are not the plate's, and what it is itself.
pub(crate) fn laid_by(
    settings: &Settings,
    tools: &[usize],
    plate: usize,
) -> Result<(Option<Settings>, TowerSettings), Failure> {
    // Nozzles of two sizes with every filament on one of them: the tower is
    // laid as on a printer of that size alone (`crate::nozzle_process::tower_view`).
    // Where it stands, and how big it is estimated to be before it is
    // planned, stays the plate's first nozzle's, as the reference's
    // estimate takes it (measured: h2_mix_four_2, its brim estimated
    // 0.686 mm wide, the 0.4 nozzle's).
    // The tower's layers are the plate's and every filament purges into it.
    let view = crate::nozzle_process::tower_view(settings, tools)?;
    // A toolchanger's stands where one of that size would.
    let place = match groups_onto_nozzles(settings) {
        true => settings,
        false => view.as_ref().unwrap_or(settings),
    };
    let mut tower = TowerSettings::from_settings(place, plate)?;
    // One filament's alone is there for the time its loops take.
    if tools.len() > 1 {
        tower.several();
    }
    Ok((view, tower))
}

/// The filaments that go through the tower of a plate printed in `printed`:
/// those, and where there is more than one the one the tower is to be of
/// (`wipe_tower_filament`, Print.cpp `Print::extruders`).
pub(crate) fn filaments(
    settings: &Settings,
    printed: &BTreeSet<usize>,
) -> Result<Vec<usize>, Failure> {
    let mut all = printed.clone();
    if printed.len() > 1 {
        all.extend(
            (settings.integer("wipe_tower_filament")?)
                .and_then(|filament| usize::try_from(filament).ok())
                .filter(|own| (1..=crate::grouping::filament_count(settings)).contains(own)),
        );
    }
    Ok(all.into_iter().collect())
}

/// Whether a plate printed in `tools` filaments has such a tower.
pub(crate) fn is_on(tower: &TowerSettings, tools: usize) -> bool {
    tower.enabled && (tools > 1 || (tools == 1 && tower.idle))
}

impl Plate<'_> {
    /// What the tower's size and place are judged by.
    pub(crate) fn ground(&self, finest_layer: f64, purge_factor: f64) -> Result<Ground, Failure> {
        let filaments: Vec<usize> = (self.filaments.iter())
            .map(|filament| filament - 1)
            .collect();
        Ok(Ground {
            bed: self.bed.unwrap_or_default(),
            nozzles: crate::nozzle_process::rack_sizes(self.settings, &filaments)?,
            filaments,
            layer_height: finest_layer,
            first_layer_height: self.first_layer_height,
            height: self.height,
            purge_factor,
        })
    }

    pub(crate) fn reckon(&self, tower: &TowerSettings) -> Result<Reckoned, Failure> {
        let settings = self.settings;
        // Objects of different layer heights share the tower: its layers
        // follow the finest one's.
        let ladder = tower_ladder(settings, self.mixed)?;
        let mixed_tower = self.mixed.filter(|mixed| mixed.tower);
        let (finest_layer, purge_factor) = match mixed_tower {
            Some(mixed) => (
                mixed.finest,
                edge_tower::purge_factor(&ladder, &mixed.objects, false),
            ),
            None => (self.layer_height, 1.0),
        };
        // Layers of different objects printed in one pass
        // (`crate::shared_pass`).
        let may_share = self.mixed.is_some()
            && self.by_layer
            && crate::shared_pass::allowed(settings, self.filaments.len(), self.bambu)?;
        // The tower as it would be with no pass shared: what the objects are
        // to keep clear of (`mixed_layering_shared_tower_footprint`).
        let apart = match mixed_tower {
            Some(_) if may_share && tower.enabled => {
                let ground = self.ground(finest_layer, purge_factor)?;
                edge_tower::estimated_size(settings, tower, &ground)?
            }
            _ => None,
        };
        // Sized for shared passes where they are sure to be made
        // (`Print::estimate_plate_wipe_tower_footprint`).
        let purge_factor = match (mixed_tower, &apart) {
            (Some(mixed), Some(size))
                if purge_factor > 1.0
                    && !self.codes
                    && !(0..self.objects.len()).any(|place| {
                        has_supports(settings, self.own.iter().find(|own| own.object == place))
                    })
                    && crate::shared_pass::sure(
                        settings,
                        &self.sharing_objects(mixed),
                        &(self.labels.iter())
                            .map(|label| label.object)
                            .collect::<Vec<_>>(),
                        &size.outline((tower.x, tower.y), 0.0),
                    )? =>
            {
                edge_tower::purge_factor(&ladder, &mixed.objects, true)
            }
            _ => purge_factor,
        };
        Ok(Reckoned {
            ladder,
            finest_layer,
            purge_factor,
            may_share,
            apart,
        })
    }

    fn sharing_objects(&self, mixed: &Mixed) -> Vec<crate::shared_pass::SharingObject> {
        (self.objects.iter().zip(&mixed.objects))
            .map(|(mesh, object)| crate::shared_pass::SharingObject {
                hull: edge_geom::convex_hull(
                    (mesh.vertices.iter())
                        .map(|v| Point2::from_mm(f64::from(v[0]), f64::from(v[1]))),
                ),
                filaments: object.filaments.clone(),
            })
            .collect()
    }

    /// Whether a tower stands on ground the printer keeps clear, or the nozzle
    /// goes down there to scrape on its side (Print.cpp
    /// `layered_print_cleareance_valid`).
    pub(crate) fn on_excluded(
        &self,
        tower: &TowerSettings,
        ground: &Ground,
    ) -> Result<bool, Failure> {
        if self.settings.texts("bed_exclude_area").is_none() {
            return Ok(false);
        }
        let Some(size) = edge_tower::estimated_size(self.settings, tower, ground)? else {
            return Ok(false);
        };
        let scrape = edge_tower::type1::scrape_reach(self.settings)?;
        crate::excluded::meets(self.settings, size.outline((tower.x, tower.y), scrape))
    }

    /// Whether a tower of `size` stands in the outline of an object, by the
    /// same rule of the reference.
    fn in_objects(&self, tower: &TowerSettings, size: Size) -> Result<bool, Failure> {
        let region = |contour: Polygon| edge_geom::ExPolygon {
            contour,
            holes: Vec::new(),
        };
        let scrape = edge_tower::type1::scrape_reach(self.settings)?;
        let around = [region(size.outline((tower.x, tower.y), scrape))];
        let hulls: Vec<edge_geom::ExPolygon> = (self.meshes().iter())
            .map(|mesh| {
                edge_geom::convex_hull(
                    (mesh.vertices.iter())
                        .map(|v| Point2::from_mm(f64::from(v[0]), f64::from(v[1]))),
                )
            })
            .filter(|hull| hull.points.len() >= 3)
            .map(region)
            .collect();
        Ok(!edge_clip::intersection(&hulls, &around)?.is_empty())
    }

    /// What stands on the plate.
    fn meshes(&self) -> Vec<&Mesh> {
        if self.objects.is_empty() {
            self.bodies.iter().map(|body| &body.solid).collect()
        } else {
            self.objects.iter().collect()
        }
    }

    /// The ground the reference places the tower by: before a first layer is
    /// raised for its nozzle (PrintApply.cpp), so by the height the project
    /// states.
    fn stated_ground(&self, reckoned: &Reckoned) -> Result<Ground, Failure> {
        Ok(Ground {
            first_layer_height: self.stated_first_layer_height,
            ..self.ground(reckoned.finest_layer, reckoned.purge_factor)?
        })
    }

    /// Where the tower goes when its saved place no longer fits it, as the
    /// reference's command line moves it before slicing (Snapmaker_Orca.cpp,
    /// PartPlate.cpp `estimate_wipe_tower_polygon`).
    pub(crate) fn moved(
        &self,
        tower: &TowerSettings,
        reckoned: &Reckoned,
    ) -> Result<Option<Moved>, Failure> {
        if self.bed.is_none() {
            return Ok(None);
        }
        let meshes = self.meshes();
        let ground = self.stated_ground(reckoned)?;
        Ok(edge_tower::relocate(
            self.settings,
            tower,
            &ground,
            crate::model::arrange::skirt_reach(self.settings),
            || tower_obstacles(self.settings, &meshes, self.own),
        )?)
    }

    /// The tower where it will stand on plate `plate` (from 0), before it is
    /// laid.
    pub(crate) fn tower(&self, plate: usize) -> Result<Option<PlateTower>, Failure> {
        let (_, mut tower) = laid_by(self.settings, self.filaments, plate)?;
        if !is_on(&tower, self.filaments.len()) {
            return Ok(None);
        }
        let reckoned = self.reckon(&tower)?;
        let ground = self.ground(reckoned.finest_layer, reckoned.purge_factor)?;
        let Some(size) = edge_tower::estimated_size(self.settings, &tower, &ground)? else {
            return Ok(None);
        };
        let moved = self.moved(&tower, &reckoned)?;
        let saved = [tower.x, tower.y];
        let room = match self.bed {
            Some(_) => edge_tower::room(
                self.settings,
                &tower,
                &self.stated_ground(&reckoned)?,
                crate::model::arrange::skirt_reach(self.settings),
            )?,
            None => None,
        };
        if let Some(moved) = moved {
            (tower.x, tower.y) = (moved.x, moved.y);
        }
        let at = (tower.x, tower.y);
        // A cone round it ends in a point at its top; it may not reach out of
        // the walls at all.
        let steps = match size.outline(at, 0.0).points.len() {
            4 => 1,
            _ => STEPS,
        };
        let part = |step: usize| step as f64 / steps as f64;
        let slabs: Vec<Slab> = (0..steps)
            .map(|step| {
                let body = Size {
                    brim: 0.0,
                    cone: size.cone.map(|reach| reach * (1.0 - part(step))),
                    ..size
                };
                Slab {
                    bottom: self.height * part(step),
                    top: self.height * part(step + 1),
                    outline: in_mm(&body.outline(at, 0.0)),
                }
            })
            .collect();
        Ok(Some(PlateTower {
            corner: [tower.x, tower.y],
            moved_from: moved.map(|_| saved),
            onto_objects: moved.is_some_and(|moved| moved.onto_objects),
            on_excluded: self.bed.is_some() && self.on_excluded(&tower, &ground)?,
            in_objects: self.in_objects(&tower, size)?,
            room,
            offset: [0.0; 2],
            width: size.width,
            depth: size.depth,
            brim: size.brim,
            height: self.height,
            turned: size.turned,
            turns: !edge_tower::is_bambu_tower(self.settings),
            ground: in_mm(&size.outline(at, 0.0)),
            slabs,
            filaments: self.filaments.to_vec(),
        }))
    }
}

fn in_mm(outline: &Polygon) -> Vec<[f64; 2]> {
    (outline.points.iter())
        .map(|p| [unscaled(p.x), unscaled(p.y)])
        .collect()
}

impl Sliced {
    /// The plate's prime tower as it was laid; none where there is none.
    /// Where it stands is `wipe_tower_x` and `wipe_tower_y` as sliced.
    pub fn laid_tower(&self) -> Result<Option<PlateTower>, Failure> {
        let laid: Vec<usize> = (self.tower.layers.iter().enumerate())
            .filter(|(_, layer)| !layer.finish.is_empty())
            .map(|(index, _)| index)
            .collect();
        let (Some(first), Some(last)) = (laid.first().copied(), laid.last().copied()) else {
            return Ok(None);
        };
        // With layers left out the tower stands lower than the print.
        let top_of =
            |index: usize| (self.tower.layers[index].z).unwrap_or_else(|| self.top_of(index));
        let height = top_of(last);
        let ground = outline_of(&self.tower.layers[first])?;
        // The brim is laid on the first layer; the walls are looked at from
        // the one over it on.
        let walls: Vec<usize> = match &laid[1..] {
            [] => vec![first],
            over => {
                // A brim may grow narrower over the first few layers.
                let (low, high) = over.split_at(over.len().min(BRIM_LAYERS));
                let step = high.len().div_ceil(STEPS).max(1);
                (low.iter().chain(high.iter().step_by(step)).copied()).collect()
            }
        };
        let mut slabs: Vec<Slab> = Vec::with_capacity(walls.len());
        for (at, index) in walls.iter().enumerate() {
            let outline = outline_of(&self.tower.layers[*index])?;
            let top = walls.get(at + 1).map_or(height, |next| top_of(*next));
            match slabs.last_mut() {
                Some(below) if alike(&below.outline, &outline) => below.top = top,
                Some(below) => {
                    let bottom = below.top;
                    slabs.push(Slab {
                        bottom,
                        top,
                        outline,
                    });
                }
                None => slabs.push(Slab {
                    bottom: 0.0,
                    top,
                    outline,
                }),
            }
        }
        let own = &self.tower_settings;
        let names = crate::Names::new(self.tools.as_deref());
        // As wide and deep as its walls come to, turned back square.
        let (sin, cos) = (-own.turned).to_radians().sin_cos();
        let span = |points: &[[f64; 2]]| {
            reach((points.iter()).map(|[x, y]| {
                let (x, y) = (x - own.x, y - own.y);
                [x * cos - y * sin, x * sin + y * cos]
            }))
        };
        let walls = slabs.last().map_or(&[][..], |slab| &slab.outline);
        let ([left, front, right, back], [low, ..]) = (span(walls), span(&ground));
        let mut filaments: Vec<usize> = self.used.iter().map(|one| names.of(*one)).collect();
        filaments.sort_unstable();
        filaments.dedup();
        Ok(Some(PlateTower {
            corner: [own.x, own.y],
            moved_from: None,
            onto_objects: false,
            on_excluded: false,
            in_objects: false,
            room: None,
            offset: [left, front],
            width: right - left,
            depth: back - front,
            brim: left - low,
            height,
            turned: own.turned,
            turns: false,
            ground,
            slabs,
            filaments,
        }))
    }
}

/// The outline round a layer of a tower, by its lines, the gaps left in the
/// wall and between the lines closed.
fn outline_of(layer: &edge_tower::TowerLayer) -> Result<Vec<[f64; 2]>, Failure> {
    let changes = (layer.changes.iter()).flat_map(|change| change.lines.iter().chain(&change.fill));
    let mut lines = Vec::new();
    for path in layer.finish.iter().chain(&layer.before).chain(changes) {
        let half = path.flow.width / 2.0;
        for ends in path.points.windows(2) {
            let [a, b] = [ends[0], ends[1]].map(|p| [unscaled(p.x), unscaled(p.y)]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let long = dx.hypot(dy);
            if long < 1e-6 {
                continue;
            }
            let (dx, dy) = (dx / long * half, dy / long * half);
            // Square ends, so that corners are whole.
            let corners = [
                [a[0] - dx + dy, a[1] - dy - dx],
                [b[0] + dx + dy, b[1] + dy - dx],
                [b[0] + dx - dy, b[1] + dy + dx],
                [a[0] - dx - dy, a[1] - dy + dx],
            ];
            lines.push(ExPolygon {
                contour: Polygon {
                    points: corners.map(|[x, y]| Point2::from_mm(x, y)).to_vec(),
                },
                holes: Vec::new(),
            });
        }
    }
    let closed = edge_clip::closing(
        &edge_clip::union_ex(&lines)?,
        scaled(2.5),
        edge_clip::Join::MITER,
    )?;
    // Where a line ends is nothing to look at.
    let closed = edge_clip::simplify(&closed, scaled(0.1))?;
    Ok((closed.iter())
        .max_by(|a, b| {
            (a.contour.signed_area_mm2().abs()).total_cmp(&b.contour.signed_area_mm2().abs())
        })
        .map(|region| in_mm(&region.contour))
        .unwrap_or_default())
}

/// The box round points, as min x, min y, max x, max y.
fn reach(points: impl Iterator<Item = [f64; 2]>) -> [f64; 4] {
    points.fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[left, front, right, back], [x, y]| [left.min(x), front.min(y), right.max(x), back.max(y)],
    )
}

/// Whether two outlines are one to look at: they reach as far and hold as
/// much, however many points each has on its way.
fn alike(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    let area = |points: &[[f64; 2]]| {
        let next = points.iter().cycle().skip(1);
        let twice: f64 = (points.iter().zip(next))
            .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
            .sum();
        twice.abs() / 2.0
    };
    let (far, near) = (reach(a.iter().copied()), reach(b.iter().copied()));
    (far.iter().zip(near)).all(|(a, b)| (a - b).abs() < 0.1)
        && (area(a) - area(b)).abs() < 0.005 * area(a)
}
