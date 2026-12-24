//! Layers an object has nothing on (GCode.cpp `collect_layers_to_print`).
//!
//! An object whose very first layer gets no line, nor a support or a raft
//! under it, would be started in mid-air: the plate is refused. The outline
//! may be there and still get none, where it is too thin for a wall or
//! eaten up by XY or elephant foot compensation. A skirt or brim does not
//! count. Every object is looked at by itself, whatever else is on the plate; a
//! part of an object above the bed, or a modifier, does not matter where
//! another part stands on it.
//!
//! Higher up, layers with nothing between two that print are a gap the
//! upper one falls through. That is said and left to the person, as there;
//! the command line refuses it (`EmptyLayers`). A gap no larger than the
//! distance supports keep, in whole layers, passes.
//!
//! Not as the reference: over a raft it allows the distance as set and not
//! in whole layers, though the raft leaves whole ones, and so refuses any
//! print on a raft whose distance is more than a layer and no multiple of
//! one. Here what the raft leaves open is allowed.

use edge_clip::{ClipError, Join};
use edge_extrusion::ExtrusionPath;
use edge_geom::{ExPolygon, Point2, scaled, unscaled};
use edge_perimeter::Perimeters;

use crate::Failure;
use crate::layer_heights::LayerHeights;
use crate::pipeline::owner_of;
use crate::regions::StageSettings;
use crate::slabs::OfPlate;

const EPSILON: f64 = 1e-4;

/// The most gaps of an object that are named.
const NAMED: usize = 5;

/// Bounds and middle, as [`owner_of`] takes them.
type Bounds = (Point2, Point2, Point2);

/// An object with nothing on some of its layers between those it prints.
#[derive(Clone, Debug, PartialEq)]
pub struct EmptyLayers {
    pub object: String,
    /// The top of the last layer under each gap and of the first over it,
    /// in mm, from the bed up.
    pub gaps: Vec<(f64, f64)>,
}

impl EmptyLayers {
    pub const GAP: &str = "Object can't be printed for empty layer between %1% and %2%.";
    pub const OBJECT: &str = "Object: %1%";
    pub const WHY: &str =
        "Maybe parts of the object at these height are too thin, or the object has faulty mesh";

    /// The message in the words `tr` gives for those above.
    pub fn said_as(&self, tr: impl Fn(&str) -> String) -> String {
        let mut said: Vec<String> = (self.gaps.iter().take(NAMED))
            .map(|(from, to)| {
                (tr(Self::GAP).replacen("%1%", &short(*from), 1)).replacen("%2%", &short(*to), 1)
            })
            .collect();
        said.push(tr(Self::OBJECT).replacen("%1%", &self.object, 1));
        said.push(tr(Self::WHY));
        said.join("\n")
    }
}

impl std::fmt::Display for EmptyLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said_as(str::to_owned))
    }
}

/// A height without the noise of adding layers up.
fn short(height: f64) -> String {
    ((height * 1e4).round() / 1e4).to_string()
}

/// What the check found of one object.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// The object, by its place on the plate.
    pub(crate) place: usize,
    /// Set where its first layer is empty.
    pub(crate) first: Option<First>,
    pub(crate) gaps: Vec<(f64, f64)>,
}

/// An empty first layer: how wide the object is where it meets the bed, if
/// it does, and what its walls there would be.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct First {
    contact: Option<f64>,
    line: f64,
    nozzle: f64,
    /// Whether nothing thinner than a line is laid.
    whole_lines: bool,
}

/// The refusal for the objects of `found` whose first layer is empty.
pub(crate) fn refusal(found: &[Found], name: impl Fn(usize) -> String) -> Option<String> {
    let mut said = vec![
        "One object has empty initial layer and can't be printed. Please Cut the bottom or \
         enable supports."
            .to_owned(),
    ];
    for one in found {
        let Some(first) = &one.first else { continue };
        let line = match first.because(&name(one.place)) {
            Some(because) => because,
            None => format!("Object: {}", name(one.place)),
        };
        // Copies of an object are one to the person.
        if !said.contains(&line) {
            said.push(line);
        }
    }
    (said.len() > 1).then(|| said.join("\n"))
}

impl First {
    /// Why an object that does stand on the bed prints nothing there
    /// (PrintObject.cpp `warn_if_first_layer_prints_nothing`).
    fn because(&self, name: &str) -> Option<String> {
        let contact = self.contact?;
        if !self.whole_lines {
            return Some(format!(
                "{name} prints nothing on the first layer: its bed contact (about {contact:.2} mm \
                 wide) is too narrow to print, so it gets no brim and starts in mid-air. Give the \
                 part a wider base or reorient it."
            ));
        }
        let line = self.line;
        // A wall vanishes a little before the contact is as narrow as it.
        let narrower = ((contact - 0.03) * 100.0).floor() / 100.0;
        let fix = if narrower >= 0.6 * self.nozzle && narrower < line {
            format!(
                "turn on Detect thin wall, or set the first-layer line width to {narrower:.2} mm \
                 or less."
            )
        } else {
            "or turn on Detect thin wall, or give the part a wider base.".to_owned()
        };
        let comma = if fix.starts_with("or") { "" } else { "," };
        Some(format!(
            "{name} prints nothing on the first layer: its bed contact (about {contact:.2} mm \
             wide) is too narrow for the first-layer wall line width ({line:.2} mm), so it gets no \
             brim and starts in mid-air. With the current settings the bed contact must be \
             comfortably wider than {line:.2} mm. To fix it, set Wall generator to \
             Arachne{comma} {fix}"
        ))
    }
}

/// What is laid for a group of objects sliced together.
pub(crate) struct Group<'a> {
    /// Its layers, those of a raft among them.
    pub(crate) heights: &'a LayerHeights,
    /// How many the objects have of their own.
    pub(crate) count: usize,
    /// How many are the raft's, and how much it leaves open.
    pub(crate) under: usize,
    pub(crate) raft_gap: f64,
    /// Walls and fill by region and by the objects' own layers.
    pub(crate) walls_by: &'a [Vec<Perimeters>],
    pub(crate) fills_by: &'a [Vec<Vec<ExtrusionPath>>],
    pub(crate) slabs: &'a OfPlate,
    /// By all layers, and which of the objects each line holds up.
    pub(crate) supports: &'a [Vec<ExtrusionPath>],
    pub(crate) holds_up: &'a [Vec<usize>],
    pub(crate) stages: &'a [StageSettings],
    /// The usual height of a layer, and the distances supports keep.
    pub(crate) layer_height: f64,
    pub(crate) top_distance: f64,
    pub(crate) bottom_distance: f64,
}

impl Group<'_> {
    /// Every line of the objects themselves on their own layer `index`.
    fn lines(&self, index: usize) -> impl Iterator<Item = &[Point2]> {
        let walls = (self.walls_by.iter()).filter_map(move |own| own.get(index));
        let fills = (self.fills_by.iter()).filter_map(move |own| own.get(index));
        walls
            .flat_map(|walls| {
                let loops = walls.loops.iter().map(|wall| &*wall.polygon.points);
                let lines = walls.gap_fill.iter().chain(&walls.over_air);
                loops.chain(lines.map(|line| &*line.points))
            })
            .chain(fills.flatten().map(|line| &*line.points))
            .filter(|line| !line.is_empty())
    }

    /// `middles` are the objects', `places` their places on the plate;
    /// `outlines` cuts one of them by itself, layer by layer, and `region`
    /// is the first region it is printed by.
    pub(crate) fn check(
        &self,
        middles: &[Bounds],
        places: &[usize],
        outlines: impl Fn(usize) -> Result<Vec<Vec<ExPolygon>>, Failure>,
        region: impl Fn(usize) -> usize,
    ) -> Result<Vec<Found>, Failure> {
        // A bare model is one object, without bounds of its own.
        let far = Point2::from_mm(1e4, 1e4);
        let anywhere = [(Point2::from_mm(-1e4, -1e4), far, far)];
        let middles = if middles.is_empty() {
            &anywhere
        } else {
            middles
        };
        let own = self.count;
        let all = 0..middles.len();
        // Objects within one another's bounds are told apart by what each is
        // cut to; whose a line is among the others its first point says.
        let cut: Vec<Option<Vec<Vec<ExPolygon>>>> = (all.clone())
            .map(|at| {
                let close = all
                    .clone()
                    .any(|other| other != at && meet(&middles[at], &middles[other]));
                close.then(|| outlines(at)).transpose()
            })
            .collect::<Result<_, _>>()?;
        let mut laid = vec![vec![false; self.under + own]; middles.len()];
        for index in 0..own {
            for line in self.lines(index) {
                laid[owner_of(middles, line[0])][self.under + index] = true;
            }
            for (at, cut) in cut.iter().enumerate() {
                if let Some(cut) = cut {
                    laid[at][self.under + index] = self.runs_through(index, &cut[index])?;
                }
            }
        }
        let held = |at: usize, layer: usize| {
            let of = (self.holds_up.get(layer)).map_or(&[][..], Vec::as_slice);
            let lines = self.supports.get(layer).into_iter().flatten().enumerate();
            lines
                .filter(move |(line, _)| of.get(*line).is_none_or(|of| *of == at))
                .map(|(_, line)| line.flow.height)
                .reduce(f64::max)
        };
        let whole = |distance: f64| {
            ((distance / self.layer_height - EPSILON).ceil() * self.layer_height).max(0.0)
        };
        let over = whole(self.top_distance);
        let under = match self.bottom_distance {
            0.0 => over,
            distance => whole(distance),
        };
        let mut found = Vec::new();
        for at in all {
            // The raft's own layers are no supports beside the object.
            let supported = (self.under..self.under + own).any(|layer| held(at, layer).is_some());
            let mut gaps = Vec::new();
            let mut first = None;
            let mut last: Option<(f64, bool)> = None;
            for (layer, lines) in laid[at].iter().enumerate() {
                let support = held(at, layer);
                if !lines && support.is_none() {
                    if layer == 0 && !self.in_bed_slab(middles, at) {
                        let cut = cut[at].as_deref();
                        first = Some(self.first(middles, at, cut, &outlines, region(at))?);
                        break;
                    }
                    continue;
                }
                let top = self.heights.top_of(layer);
                let bottom = (layer.checked_sub(self.under))
                    .and_then(|index| self.slab_under(middles, at, index))
                    .map(|index| self.under + index)
                    .unwrap_or(layer);
                let bottom = self.heights.top_of(bottom) - self.heights.height_of(bottom);
                let bottom = bottom.min(top - support.unwrap_or(0.0));
                let mut open = match support {
                    Some(_) => under,
                    None if supported => over.max(under),
                    None => over,
                };
                if last.is_some_and(|(_, support)| support) {
                    open = open.max(self.raft_gap);
                }
                let (under, _) = last.unwrap_or((0.0, false));
                if bottom > under + open + 2.0 * EPSILON {
                    gaps.push((under, top));
                }
                last = Some((top, support.is_some()));
            }
            if first.is_some() || !gaps.is_empty() {
                found.push(Found {
                    place: places.get(at).copied().unwrap_or(at),
                    first,
                    gaps,
                });
            }
        }
        Ok(found)
    }

    /// Whether any line on layer `index` runs through `outline`.
    fn runs_through(&self, index: usize, outline: &[ExPolygon]) -> Result<bool, ClipError> {
        if outline.is_empty() {
            return Ok(false);
        }
        let grown = edge_clip::offset(outline, scaled(0.05), Join::MITER)?;
        let lines: Vec<Vec<Point2>> = self.lines(index).map(<[Point2]>::to_vec).collect();
        Ok(!edge_clip::clip_lines(&lines, &grown)?.is_empty())
    }

    /// The slabs of object `at`, by the layer each is laid on.
    fn slabs_of(
        &self,
        middles: &[Bounds],
        at: usize,
        index: usize,
    ) -> impl Iterator<Item = &crate::slabs::Slab> {
        let bounds = middles[at];
        (0..self.walls_by.len())
            .filter_map(move |slot| self.slabs.at(slot, index))
            .flat_map(|laid| &laid.slabs)
            .filter(move |slab| {
                let points = slab.area.iter().flat_map(|island| &island.contour.points);
                points.into_iter().any(|point| within(&bounds, *point))
            })
    }

    /// The lowest layer of the slabs laid on layer `index`, if any are.
    fn slab_under(&self, middles: &[Bounds], at: usize, index: usize) -> Option<usize> {
        (self.slabs_of(middles, at, index))
            .map(|slab| slab.bottom)
            .min()
    }

    /// Whether what stands on the bed is laid higher up, in a slab that
    /// reaches down to it.
    fn in_bed_slab(&self, middles: &[Bounds], at: usize) -> bool {
        self.under == 0
            && (0..self.count).any(|index| self.slab_under(middles, at, index) == Some(0))
    }

    /// Of an object with nothing on its first layer, how it stands on it.
    fn first(
        &self,
        middles: &[Bounds],
        at: usize,
        cut: Option<&[Vec<ExPolygon>]>,
        outlines: &impl Fn(usize) -> Result<Vec<Vec<ExPolygon>>, Failure>,
        region: usize,
    ) -> Result<First, Failure> {
        let own;
        let outline = match cut {
            Some(cut) => &cut[0],
            None => {
                own = outlines(at)?;
                &own[0]
            }
        };
        let (low, high, _) = middles[at];
        let (mut least, mut most) = (0, (high.x - low.x).max(high.y - low.y));
        // Until nothing is left of it, shrunk from both sides.
        while most - least > scaled(0.002) {
            let middle = least + (most - least) / 2;
            if edge_clip::offset(outline, -middle / 2, Join::MITER)?.is_empty() {
                most = middle;
            } else {
                least = middle;
            }
        }
        let walls = &self.stages.get(region).ok_or("nothing is sliced")?.walls;
        let line = walls.params(self.heights.height_of(0), true)?.outer.width;
        Ok(First {
            contact: (!outline.is_empty()).then(|| unscaled(most)),
            line,
            nozzle: walls.nozzle_diameter,
            whole_lines: walls.arachne.is_none() && !walls.finds_thin_walls(),
        })
    }
}

/// How near bounds may be before their objects are not told apart by them.
const CLEAR: f64 = 0.5;

fn meet(a: &Bounds, b: &Bounds) -> bool {
    let clear = scaled(CLEAR);
    a.0.x - clear < b.1.x && b.0.x - clear < a.1.x && a.0.y - clear < b.1.y && b.0.y - clear < a.1.y
}

fn within((low, high, _): &Bounds, point: Point2) -> bool {
    let near = scaled(0.01);
    (low.x - near..=high.x + near).contains(&point.x)
        && (low.y - near..=high.y + near).contains(&point.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_is_said_as_the_reference_says_it() {
        let found = EmptyLayers {
            object: "vase".into(),
            gaps: vec![(4.050000000000001, 6.25); 7],
        };
        let said = found.to_string();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 7);
        assert_eq!(
            lines[0],
            "Object can't be printed for empty layer between 4.05 and 6.25."
        );
        assert_eq!(lines[5], "Object: vase");
    }

    #[test]
    fn a_refusal_names_each_object_once_and_says_what_helps() {
        let first = |contact| {
            Some(First {
                contact,
                line: 0.5,
                nozzle: 0.4,
                whole_lines: true,
            })
        };
        let of = |place, first| Found {
            place,
            first,
            gaps: Vec::new(),
        };
        let found = [
            of(0, first(None)),
            of(1, first(Some(0.4))),
            of(2, first(Some(0.4))),
            of(3, None),
        ];
        let name = |place: usize| ["ball", "cone", "cone", "box"][place].to_owned();
        let said = refusal(&found, name).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 3, "{said}");
        assert_eq!(lines[1], "Object: ball");
        assert!(lines[2].starts_with("cone prints nothing on the first layer: its bed contact"));
        assert!(lines[2].contains("set the first-layer line width to 0.37 mm or less"));
        assert_eq!(refusal(&found[3..], name), None);
    }
}
