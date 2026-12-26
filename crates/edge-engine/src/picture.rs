//! Pictures printed with the filaments at hand: a mixed filament whose row
//! has a picture (`ImageWeighted`) lays a surface's lines and the walls in
//! short stretches, each in whichever of its filaments the picture asks for
//! there (ImageFill.cpp, ImageRowWalls.cpp, Fill.cpp
//! `split_top_infill_by_image_row`).
//!
//! The row on the solid infill has the picture on every surface, whatever
//! filament is named for the top and the bottom, and what of the solid infill
//! doesn't show is laid in the part's own filament. The row on the outer wall,
//! or else on the walls, has it on the walls.

pub(crate) mod lay;
pub(crate) mod paint;
pub(crate) mod params;
pub(crate) mod png;
pub(crate) mod stripes;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use edge_config::Settings;
use edge_config::mixed::{Mixed, Turns};
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{Point2, unscaled};

use self::lay::{Laid, Run, Sample};
use self::params::{Params, Rgb};
use self::png::Pixels;
use self::stripes::Mixes;
use crate::OwnVolume;
use crate::features::Features;

/// Where a part keeps how its picture lies on it.
const OF_PART: &str = "image_fill_params";

/// A mixed filament laid by a picture.
#[derive(Clone, Debug)]
struct Row {
    params: Params,
    pixels: Option<Arc<Pixels>>,
    /// The filaments it may be laid in, each with its colour.
    filaments: Vec<(usize, Rgb)>,
    /// For walls that show it by how wide they are.
    mixes: Option<Arc<Mixes>>,
}

/// The plate's mixed filaments that are laid by a picture, by their numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pictures {
    rows: BTreeMap<usize, Row>,
    /// The colour of each loaded filament.
    colours: Arc<Vec<Rgb>>,
}

/// What is laid by a picture in one region.
#[derive(Clone, Debug)]
pub(crate) struct OnRegion {
    /// On its solid infill, and on its walls.
    solid: Option<Side>,
    walls: Option<Side>,
    /// The filament the walls are said to be in: the row's number.
    pub(crate) row: usize,
    /// How far apart the walls are looked at on each layer, in mm: as wide as
    /// the outer one is laid.
    pub(crate) spacing: Vec<f32>,
    /// The filament of what the picture leaves bare, which may be a mixed one.
    pub(crate) base: usize,
    colours: Arc<Vec<Rgb>>,
}

/// A picture laid on a part, with the filaments it is laid in.
#[derive(Clone, Debug)]
struct Side {
    laid: Laid,
    filaments: Vec<(usize, Rgb)>,
    mixes: Option<Arc<Mixes>>,
}

impl Side {
    /// How far apart two places at one height are ([`Laid::between`]).
    fn between(&self, z: f64) -> impl Fn([f64; 2], [f64; 2]) -> f64 {
        move |[ax, ay], [bx, by]| self.laid.between([ax, ay, z], [bx, by, z])
    }
}

/// The colour of each filament, from the first.
fn colours(settings: &Settings) -> Vec<Rgb> {
    let own = settings.texts("filament_colour").unwrap_or(&[]);
    (own.iter())
        .map(|colour| {
            let [r, g, b, _] = crate::flush::rgba(colour);
            [r, g, b].map(|part| f32::from(part) / 255.0)
        })
        .collect()
}

impl Pictures {
    /// Reads those of the rows in `used`, from the pictures the project has,
    /// and says what can't be laid as asked.
    pub(crate) fn read(
        settings: &Settings,
        mixed: &Mixed,
        used: &[usize],
        files: &BTreeMap<String, Arc<Vec<u8>>>,
    ) -> (Self, Vec<String>) {
        let colours = colours(settings);
        let (mut rows, mut notes) = (BTreeMap::new(), Vec::new());
        // One read for each file, however many rows have it.
        let mut read: BTreeMap<&str, Result<Arc<Pixels>, String>> = BTreeMap::new();
        for number in used {
            let Some(row) = (mixed.row(*number)).filter(|row| row.turns == Turns::Picture) else {
                continue;
            };
            let name = crate::mixed::called(mixed, *number);
            let mut say = |what: &str| notes.push(format!("{name}: {what}"));
            if row.picture.is_empty() {
                say(
                    "it is to be laid by a picture (m3) and has none (ir): its filaments are laid in turns",
                );
                continue;
            }
            let Some(params) = Params::of_row(&row.picture) else {
                say("how its picture lies (ir) can't be read: its filaments are laid in turns");
                continue;
            };
            let filaments: Vec<(usize, Rgb)> = (mixed.made_of(*number).into_iter())
                .filter_map(|filament| Some((filament, *colours.get(filament - 1)?)))
                .collect();
            if filaments.len() < 2 {
                say(
                    "its picture needs two filaments with a colour: its filaments are laid in turns",
                );
                continue;
            }
            const BARE: &str = "what it was to colour is printed in the part's own filament";
            let mut pixels = None;
            if !params.asset.is_empty() {
                let found = files.get_key_value(&params.asset).map(|(name, file)| {
                    (read.entry(name.as_str()))
                        .or_insert_with(|| Pixels::read(file).map(Arc::new))
                        .clone()
                });
                match found {
                    Some(Ok(own)) => pixels = Some(own),
                    Some(Err(why)) => say(&format!("its picture can't be read, {why}: {BARE}")),
                    None => say(&format!("its picture is not in the project: {BARE}")),
                }
            } else if params.gradient.is_none() {
                say(&format!("it names no picture: {BARE}"));
            }
            // A row that says nothing of where it goes is for the walls.
            let mixes = (params.stripes && (params.walls || !params.tops))
                .then(|| Arc::new(Mixes::new(&filaments)));
            rows.insert(
                *number,
                Row {
                    params,
                    pixels,
                    filaments,
                    mixes,
                },
            );
        }
        let colours = Arc::new(colours);
        (Self { rows, colours }, notes)
    }

    pub(crate) fn numbers(&self) -> BTreeSet<usize> {
        self.rows.keys().copied().collect()
    }

    /// What is laid by a picture on a part in the filaments of `features`.
    pub(crate) fn on(&self, features: &Features, part: &OwnVolume) -> Option<OnRegion> {
        let placed = part.placed?;
        let own = (part.settings.iter())
            .find(|(key, _)| key == OF_PART)
            .and_then(|(_, line)| Params::read(line));
        let side = |number: usize| {
            let row = self.rows.get(&number)?;
            let laid = Laid::new(
                row.params.clone(),
                row.pixels.clone(),
                own.as_ref(),
                (placed.low, placed.high),
                &placed.to_plate,
            )?;
            Some(Side {
                laid,
                filaments: row.filaments.clone(),
                mixes: row.mixes.clone(),
            })
        };
        let (solid, walls) = (side(features.solid), side(features.outer_wall()));
        (solid.is_some() || walls.is_some()).then(|| OnRegion {
            solid,
            walls,
            row: features.outer_wall(),
            spacing: Vec::new(),
            base: features.given(),
            colours: Arc::clone(&self.colours),
        })
    }
}

/// Whether a line is of the solid infill, which the row on it governs whole
/// (ExtrusionEntity.hpp `is_solid_infill`).
fn is_solid(role: Role) -> bool {
    matches!(
        role,
        Role::BridgeInfill
            | Role::InternalBridge
            | Role::SolidInfill
            | Role::TopSolidInfill
            | Role::BottomSurface
            | Role::BottomOverSupport
            | Role::Ironing
    )
}

/// The loaded filaments of what a picture leaves bare on a layer.
pub(crate) struct Base<'a> {
    /// Of what is not seen: one, whatever the regions laid as one are painted
    /// in, as no change shows there.
    pub(crate) hidden: usize,
    /// Of each place that is.
    pub(crate) at: &'a dyn Fn([f64; 2]) -> usize,
    /// What lies on the part a place is on, where several are laid as one.
    pub(crate) on: Whose<'a>,
}

/// What lies on the part a place is on, where that is not the first of those
/// laid as one. The reference has the first one's picture on them all, so that
/// the others get a corner of it or what is at its edge.
pub(crate) type Whose<'a> = &'a dyn Fn([f64; 2]) -> Option<&'a OnRegion>;

impl Base<'_> {
    /// Of a line that is laid in one, by where it begins.
    fn of(&self, points: &[Point2]) -> usize {
        points.first().map_or(self.hidden, |at| {
            (self.at)([unscaled(at.x), unscaled(at.y)])
        })
    }
}

impl OnRegion {
    /// A line of fill in as many pieces as the picture asks for, each with its
    /// filament; none where the line has nothing to do with it. `role` is that
    /// of the surface the line helps to fill, `z` where the surface is on the
    /// plate as the parts stand on it, in mm, and `base` the filament of what
    /// the picture leaves bare on the layer.
    pub(crate) fn fill(
        &self,
        path: &ExtrusionPath,
        role: Role,
        z: f64,
        base: &Base<'_>,
    ) -> Option<Vec<(usize, ExtrusionPath)>> {
        let side = self.solid.as_ref().filter(|_| is_solid(role))?;
        let way = match role {
            Role::TopSolidInfill | Role::Ironing => [0.0, 0.0, 1.0],
            Role::BottomSurface | Role::BottomOverSupport => [0.0, 0.0, -1.0],
            _ => return Some(vec![(base.hidden, path.clone())]),
        };
        let spacing = path.flow.width as f32;
        let samples = lay::samples(&path.points, spacing, side.between(z), |[x, y], _| {
            let laid = &(base.on)([x, y])
                .and_then(|on| on.solid.as_ref())
                .unwrap_or(side)
                .laid;
            let at = [x, y, z];
            (laid.lands(at, way))
                .then(|| laid.colour(at, way))
                .flatten()
        });
        // As the walls: what the picture leaves bare is a run of its own. The
        // reference lets it go with what is before it along a straight line of
        // a top surface, and leaves it to the part's filament only where the
        // whole line has none.
        let bare = lay::Bare {
            at: base.at,
            colours: &self.colours,
        };
        let runs = lay::runs(&samples, &side.filaments, spacing, Some(&bare));
        if runs.is_empty() {
            return Some(vec![(base.of(&path.points), path.clone())]);
        }
        let pieces = lay::cut(&path.points, &lay::ends(&runs));
        Some(
            (runs.iter().zip(pieces))
                .filter(|(_, points)| !points.is_empty())
                .map(|(run, points)| {
                    let piece = ExtrusionPath {
                        points,
                        ..path.clone()
                    };
                    (run.filament, piece)
                })
                .collect(),
        )
    }

    /// Whether walls are laid in a picture's filaments.
    pub(crate) fn has_walls(&self) -> bool {
        (self.walls.as_ref()).is_some_and(|side| side.mixes.is_none())
    }

    /// Whether they show it by how wide they are, in the filament whose turn
    /// it is.
    pub(crate) fn has_stripes(&self) -> bool {
        (self.walls.as_ref()).is_some_and(|side| side.mixes.is_some())
    }

    /// Whether the picture is laid on a wall so many from the outside that is
    /// in its row: on the outer one and the one behind it, which shines
    /// through. What is further in is in the part's own filament.
    pub(crate) fn takes(&self, depth: usize) -> bool {
        self.has_walls() && depth <= 1
    }

    /// A wall, its lines end to end from where it is opened, in as many
    /// pieces as the picture asks for, each with its filament. Material is on
    /// the left of the lines; `z` is the top of layer `layer` on the plate as
    /// the parts stand on it, in mm, `seen` whether a place is seen from
    /// above, and `base` the filament of what the picture leaves bare.
    pub(crate) fn wall(
        &self,
        lines: &[ExtrusionPath],
        (layer, z): (usize, f64),
        base: &Base<'_>,
        seen: impl Fn([f64; 2]) -> bool,
    ) -> Vec<(usize, Vec<ExtrusionPath>)> {
        let whole = || {
            let begins = lines.first().map_or(&[][..], |line| &line.points);
            vec![(base.of(begins), lines.to_vec())]
        };
        let Some(side) = &self.walls else {
            return whole();
        };
        let (samples, spacing) = self.along(side, lines, (layer, z), base.on, seen);
        let bare = lay::Bare {
            at: base.at,
            colours: &self.colours,
        };
        let runs = lay::runs(&samples, &side.filaments, spacing, Some(&bare));
        if runs.is_empty() {
            return whole();
        }
        let pieces = cut_at(lines, &lay::ends(&runs));
        (runs.iter().zip(pieces))
            .filter(|(_, lines)| !lines.is_empty())
            .map(|(run, lines)| (run.filament, lines))
            .collect()
    }

    /// An outer wall in `filament`, whose turn it is, laid wider and narrower
    /// along its way as the picture has more of that filament or less: one
    /// line in pieces, end to end. None where it stays as it is.
    pub(crate) fn striped(
        &self,
        lines: &[ExtrusionPath],
        on_layer: (usize, f64),
        filament: usize,
        on: Whose<'_>,
        seen: impl Fn([f64; 2]) -> bool,
    ) -> Option<Vec<ExtrusionPath>> {
        let side = self.walls.as_ref()?;
        let mixes = side.mixes.as_ref()?;
        let (samples, spacing) = self.along(side, lines, on_layer, on, seen);
        let steps: Vec<i32> = (samples.iter())
            .map(|sample| match sample.colour {
                Some(colour) => mixes.step(colour, filament),
                None => Some(0),
            })
            .collect::<Option<_>>()?;
        let stretches = stripes::stretches(&samples, &steps, spacing);
        if stretches.iter().all(|(_, step)| *step == 0) {
            return None;
        }
        let runs: Vec<Run> = stretches.iter().map(|(run, _)| *run).collect();
        let pieces = (stretches.iter().map(|(_, step)| *step))
            .zip(cut_at(lines, &lay::ends(&runs)))
            .collect();
        Some(stripes::widened(pieces, side.laid.params.stripe_depth))
    }

    /// What the picture has along a wall, and how far apart that is looked at.
    fn along(
        &self,
        side: &Side,
        lines: &[ExtrusionPath],
        (layer, z): (usize, f64),
        on: Whose<'_>,
        seen: impl Fn([f64; 2]) -> bool,
    ) -> (Vec<Sample>, f32) {
        const UP: [f64; 3] = [0.0, 0.0, 1.0];
        // A row that says nothing of where it goes is laid on the walls it is
        // named for.
        let (tops, walls) = (side.laid.params.tops, side.laid.params.walls);
        let walls = walls || !tops;
        let spacing = (self.spacing.get(layer).copied())
            .filter(|width| *width > 0.05)
            .unwrap_or(0.4);
        let mut points: Vec<Point2> = Vec::new();
        for line in lines {
            points.extend(&line.points[usize::from(!points.is_empty())..]);
        }
        let ways: Vec<[f64; 3]> = (points.windows(2))
            .map(|ends| {
                let along = [ends[1].x - ends[0].x, ends[1].y - ends[0].y].map(|by| by as f64);
                let long = along[0].hypot(along[1]).max(1.0);
                [along[1] / long, -along[0] / long, 0.0]
            })
            .collect();
        let samples = lay::samples(&points, spacing, side.between(z), |[x, y], stretch| {
            let laid = &on([x, y])
                .and_then(|on| on.walls.as_ref())
                .unwrap_or(side)
                .laid;
            let at = [x, y, z];
            // The rim of a surface that has the picture goes on with it.
            if tops && laid.lands(at, UP) && seen([x, y]) {
                return laid.colour(at, UP);
            }
            let way = *ways.get(stretch)?;
            (walls && laid.lands(at, way))
                .then(|| laid.colour(at, way))
                .flatten()
        });
        (samples, spacing)
    }
}

/// A wall, its lines end to end, cut at so many mm along it, into one piece
/// more than there are places.
fn cut_at(lines: &[ExtrusionPath], places: &[f64]) -> Vec<Vec<ExtrusionPath>> {
    let mut pieces: Vec<Vec<ExtrusionPath>> = vec![Vec::new(); places.len() + 1];
    let (mut at, mut before) = (0, 0.0);
    for line in lines {
        let long = line.length_mm();
        let within: Vec<f64> = (places[at..].iter())
            .take_while(|place| **place < before + long)
            .map(|place| place - before)
            .collect();
        let cut = lay::cut(&line.points, &within);
        for (nth, points) in cut.into_iter().enumerate() {
            if points.is_empty() {
                continue;
            }
            let theirs = &mut pieces[at + nth];
            theirs.push(ExtrusionPath {
                points,
                // From the seam on round the wall.
                part: line.part | ExtrusionPath::KEPT_WAY,
                in_turn: !theirs.is_empty(),
                ..line.clone()
            });
        }
        at += within.len();
        before += long;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use edge_extrusion::Flow;
    use edge_geom::Point2;

    use super::png::tests::picture;
    use super::*;

    const STAYS: [[f64; 4]; 3] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    /// A picture that is black on the left and white on the right, round a post
    /// of 20 mm about the middle, in filaments 2 and 3 on a part in the first.
    fn round(line: &str) -> OnRegion {
        let params = Params::read(&format!("v=1;proj=1;axis=2;rs=2;{line}")).unwrap();
        let pixels = Pixels::read(&picture(2, &[[0; 3], [255; 3]])).unwrap();
        let corners = ([-10.0, -10.0, 0.0], [10.0, 10.0, 5.0]);
        OnRegion {
            solid: None,
            walls: Some(Side {
                laid: Laid::new(params, Some(Arc::new(pixels)), None, corners, &STAYS).unwrap(),
                filaments: vec![(2, [0.0; 3]), (3, [1.0; 3])],
                mixes: None,
            }),
            row: 4,
            spacing: vec![0.4],
            base: 1,
            colours: Arc::new(vec![[0.5; 3], [0.0; 3], [1.0; 3]]),
        }
    }

    /// Once round a circle, as a wall or, the other way, as that of a hole.
    fn circle(radius: f64, hole: bool) -> ExtrusionPath {
        let at = |step: i32| {
            let turn = f64::from(if hole { -step } else { step }) * std::f64::consts::TAU / 64.0;
            Point2::from_mm(radius * turn.cos(), radius * turn.sin())
        };
        ExtrusionPath {
            points: (0..=64).map(at).collect(),
            role: Role::ExternalPerimeter,
            flow: Flow::new(0.4, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        }
    }

    /// Bare in one filament wherever it is.
    fn cut(own: &OnRegion, wall: ExtrusionPath) -> Vec<(usize, Vec<ExtrusionPath>)> {
        let base = Base {
            hidden: own.base,
            at: &|_| own.base,
            on: &|_| None,
        };
        own.wall(&[wall], (0, 1.0), &base, |_| false)
    }

    /// The filaments of its pieces, each with its part of the wall in
    /// quarters.
    fn pieces(own: &OnRegion, wall: ExtrusionPath) -> Vec<(usize, f64)> {
        let whole = wall.length_mm();
        let long =
            |lines: &[ExtrusionPath]| -> f64 { lines.iter().map(ExtrusionPath::length_mm).sum() };
        let pieces: Vec<(usize, f64)> = (cut(own, wall).iter())
            .map(|(filament, lines)| (*filament, long(lines)))
            .collect();
        let sum: f64 = pieces.iter().map(|(_, long)| long).sum();
        assert!((sum - whole).abs() < 1e-3, "{sum} of {whole}");
        (pieces.into_iter())
            .map(|(filament, long)| (filament, (long / whole * 4.0).round()))
            .collect()
    }

    /// The picture begins and ends on the left, and the wall on the right, in
    /// the middle of it. The reference takes a hole's wall for one that faces
    /// outwards as well.
    #[test]
    fn a_hole_faces_the_axis_of_what_is_wrapped_round_the_part() {
        let outside = round("");
        let wall = pieces(&outside, circle(10.0, false));
        assert_eq!(wall, [(3, 2.0), (2, 2.0)]);
        assert_eq!(pieces(&outside, circle(5.0, true)), [(1, 4.0)]);
        let inside = round("an=1");
        assert_eq!(pieces(&inside, circle(10.0, false)), [(1, 4.0)]);
        assert_eq!(pieces(&inside, circle(5.0, true)), [(2, 2.0), (3, 2.0)]);
        let every = round("pf=1");
        assert_eq!(pieces(&every, circle(5.0, true)).len(), 2);
    }

    /// Each piece is laid the way the wall goes.
    #[test]
    fn pieces_of_a_wall_keep_its_way() {
        let own = round("");
        let laid = cut(&own, circle(10.0, false));
        assert!((laid.iter().flat_map(|(_, lines)| lines)).all(ExtrusionPath::keeps_way));
        // What it all has in one filament is as it was.
        let whole = cut(&own, circle(5.0, true));
        assert_eq!(whole.len(), 1);
    }
}
