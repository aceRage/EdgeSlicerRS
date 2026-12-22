//! The shared tool pass (`mixed_layering_shared_pass`): layers of different
//! objects less than the finest layer height apart print in one pass of
//! each filament, and share their tool changes (ToolOrdering.cpp
//! `plan_shared_pass`). Here it is settled which layers do; `edge-tower`
//! has the rule and `edge-gcode` the writing.

use edge_adhesion::AdhesionSettings;
use edge_config::Settings;
use edge_geom::{ExPolygon, Point2, Polygon};

use crate::Failure;

const EPSILON: f64 = 1e-4;

/// The layers of a print, those printed in one pass together.
#[derive(Clone, Debug, Default)]
pub(crate) struct Passes {
    /// For each layer the lowest of its pass: itself where it is alone.
    anchors: Vec<usize>,
    /// Whether objects that could share stand too close to each other, or
    /// any too close to the prime tower (`close_pairs`, `near_tower`).
    pub(crate) crowded: bool,
}

impl Passes {
    /// Every layer alone.
    pub(crate) fn alone(count: usize) -> Self {
        Self {
            anchors: (0..count).collect(),
            crowded: false,
        }
    }

    /// The lowest layer of the pass `layer` prints in.
    pub(crate) fn anchor(&self, layer: usize) -> usize {
        self.anchors.get(layer).copied().unwrap_or(layer)
    }

    /// The layers of the pass `anchor` begins, itself first; none for a
    /// layer that is in the pass of another.
    pub(crate) fn members(&self, anchor: usize) -> std::ops::Range<usize> {
        if self.anchor(anchor) != anchor {
            return anchor..anchor;
        }
        let more = (self.anchors.iter().skip(anchor + 1))
            .take_while(|of| **of == anchor)
            .count();
        anchor..anchor + 1 + more
    }

    /// How many layers print in a pass with another.
    pub(crate) fn sharing(&self) -> usize {
        (0..self.anchors.len())
            .map(|layer| self.members(layer).len())
            .filter(|count| *count > 1)
            .sum()
    }

    /// Each layer's tools with a pass's put together at its lowest.
    pub(crate) fn merged(&self, tools: &[Vec<usize>]) -> Vec<Vec<usize>> {
        (0..tools.len())
            .map(|layer| {
                let mut all: Vec<usize> = tools[self.members(layer)].concat();
                all.sort_unstable();
                all.dedup();
                all
            })
            .collect()
    }

    /// The outlines of a pass's layers together, where they are not one
    /// layer's: the objects of a pass are each on one of its layers.
    pub(crate) fn outlines(&self, outlines: &[&[ExPolygon]]) -> Vec<Vec<ExPolygon>> {
        (0..outlines.len())
            .map(|layer| match self.members(layer) {
                members if members.len() > 1 => outlines[members].concat(),
                _ => Vec::new(),
            })
            .collect()
    }
}

/// One object as the plan sees it.
pub(crate) struct SharingObject {
    /// Its outline on the bed over its whole height, supports and all.
    pub(crate) hull: Polygon,
    /// The filaments it prints in.
    pub(crate) filaments: Vec<usize>,
}

/// One layer as the plan sees it.
pub(crate) struct SharingLayer {
    pub(crate) top: f64,
    /// The objects with a layer or a support layer there.
    pub(crate) objects: Vec<usize>,
    /// Whether one of them has a layer of its own there.
    pub(crate) own: bool,
}

/// Whether the settings let layers share a pass at all, before it is asked
/// where the objects stand.
pub(crate) fn allowed(settings: &Settings, tools: usize) -> Result<bool, Failure> {
    if settings.flag("mixed_layering_shared_pass")? == Some(false) || tools < 2 {
        return Ok(false);
    }
    // A skirt over more than the first layer, or a draft shield, runs
    // between the objects.
    let adhesion = AdhesionSettings::from_settings(settings)?;
    let shield = settings.text("draft_shield") == Some("enabled");
    if settings.integer("skirt_loops")?.unwrap_or(1) > 0 && (adhesion.skirt_height > 1 || shield) {
        return Ok(false);
    }
    Ok(printer_allows(settings))
}

/// A second nozzle may stay at the print's height while the first goes
/// between the objects: only printers known to park the idle tools
/// (`mixed_layering_shared_printer_allows`), the Snapmaker U1's family and
/// the Prusa XL. Not done yet on a Bambu Lab printer of two nozzles, which
/// the reference allows ([`not_done`]).
fn printer_allows(settings: &Settings) -> bool {
    let model = settings
        .text("printer_model")
        .unwrap_or("")
        .to_ascii_lowercase();
    let notes = settings.text("printer_notes").unwrap_or("");
    nozzles(settings) <= 1
        || (model.contains("snapmaker") && model.contains("u1"))
        || (notes.contains("PRINTER_VENDOR_PRUSA3D") && notes.contains("PRINTER_MODEL_XL"))
}

fn nozzles(settings: &Settings) -> usize {
    if settings.flag("single_extruder_multi_material").ok() == Some(Some(true)) {
        1
    } else {
        settings.texts("nozzle_diameter").map_or(1, <[String]>::len)
    }
}

/// Said where the reference would have layers share a pass on a printer
/// this does not do it for.
pub(crate) fn not_done(settings: &Settings, tools: usize) -> Option<String> {
    let model = settings.text("printer_model").unwrap_or("");
    (settings.flag("mixed_layering_shared_pass").ok().flatten() != Some(false)
        && tools > 1
        && nozzles(settings) > 1
        && model.starts_with("Bambu Lab"))
    .then(|| {
        "mixed_layering_shared_pass \"1\": not followed on a printer of two nozzles; objects of \
         different layer heights each make their own tool changes"
            .to_owned()
    })
}

/// How far a side scrape reaches from the prime tower
/// (`prime_tower_side_scrape_margin`).
fn scrape_margin(settings: &Settings) -> Result<f64, Failure> {
    if settings.flag("prime_tower_side_scrape")? != Some(true) {
        return Ok(0.0);
    }
    let of = |key: &str| settings.float(key).map(|value| value.unwrap_or(0.0));
    Ok((of("prime_tower_side_scrape_wall_gap")? + of("prime_tower_side_scrape_length")?).max(0.0))
}

/// The widest nozzle's clearance between objects that share a pass.
pub(crate) fn clearance(settings: &Settings) -> Result<f64, Failure> {
    let widest = (settings
        .floats("nozzle_diameter")?
        .unwrap_or_default()
        .iter())
    .flatten()
    .copied()
    .fold(0.0, f64::max);
    Ok(edge_tower::shared_clearance(widest))
}

/// Whether each two objects may share a pass: with a filament in common,
/// and clear of each other and both of the prime tower; and whether any may
/// not for standing too close.
fn sharing(
    settings: &Settings,
    objects: &[SharingObject],
    tower: Option<&Polygon>,
    more: f64,
) -> Result<(Vec<Vec<bool>>, bool), Failure> {
    let clearance = clearance(settings)? + more;
    let one = std::slice::from_ref::<Polygon>;
    let mut clear = vec![true; objects.len()];
    if let Some(tower) = tower {
        let clearance = clearance + scrape_margin(settings)?;
        for (object, clear) in objects.iter().zip(&mut clear) {
            *clear = edge_tower::hulls_clear(one(&object.hull), one(tower), clearance)?;
        }
    }
    let mut crowded = clear.contains(&false);
    let mut share = vec![vec![false; objects.len()]; objects.len()];
    for a in 0..objects.len() {
        for b in a + 1..objects.len() {
            let common = (objects[a].filaments.iter())
                .any(|filament| objects[b].filaments.contains(filament));
            if !(clear[a] && clear[b] && common) {
                continue;
            }
            let may =
                edge_tower::hulls_clear(one(&objects[a].hull), one(&objects[b].hull), clearance)?;
            (share[a][b], share[b][a]) = (may, may);
            crowded |= !may;
        }
    }
    Ok((share, crowded))
}

/// Whether the tower may be sized for shared passes before anything is
/// sliced: every two objects are sure to share, by 1 mm more than slicing
/// asks for (WipeTowerEstimate.cpp `mixed_layering_shared_estimate`).
/// `copy_of` says which objects are copies of one another, whose layers are
/// the same.
pub(crate) fn sure(
    settings: &Settings,
    objects: &[SharingObject],
    copy_of: &[usize],
    tower: &Polygon,
) -> Result<bool, Failure> {
    let (share, _) = sharing(settings, objects, Some(tower), 1.0)?;
    let alike = |a: usize, b: usize| copy_of.get(a).is_some_and(|of| copy_of.get(b) == Some(of));
    Ok(
        (0..objects.len())
            .all(|a| (0..objects.len()).all(|b| a == b || alike(a, b) || share[a][b])),
    )
}

/// Which layers share a pass (`plan_shared_pass`): `tools` are each layer's
/// and `codes` the heights G-code is set at, whose layers stay alone, as it
/// goes before the whole pass otherwise. Every layer alone where sharing
/// saves no tool change.
pub(crate) fn plan(
    settings: &Settings,
    ladder: &edge_tower::Ladder,
    layers: &[SharingLayer],
    objects: &[SharingObject],
    tower: Option<&Polygon>,
    codes: &[f64],
    tools: &[Vec<usize>],
) -> Result<Passes, Failure> {
    let (share, crowded) = sharing(settings, objects, tower, 0.0)?;
    let mut shared: Vec<edge_tower::SharedLayer> = (layers.iter().enumerate())
        .map(|(index, layer)| edge_tower::SharedLayer {
            z: layer.top,
            objects: layer.objects.clone(),
            groupable: index > 0 && layer.own,
            span: ladder.threshold(layer.top),
        })
        .collect();
    for code in codes {
        for index in 0..layers.len() {
            let half = |other: usize| 0.5 * (layers[index].top + layers[other].top);
            let above = index == 0 || *code > half(index - 1);
            let below = index + 1 == layers.len() || *code <= half(index + 1);
            shared[index].groupable &= !(above && below);
        }
    }
    let anchors = edge_tower::shared_groups(&shared, |a, b| share[a][b]);
    let (without, with) = edge_tower::shared_tool_changes(tools, &anchors);
    let planned = Passes { anchors, crowded };
    if planned.sharing() > 0 && with >= without {
        return Ok(Passes::alone(layers.len()));
    }
    Ok(planned)
}

/// The prime tower's place on the bed as it is estimated, brim and all.
pub(crate) fn tower_outline((x, y): (f64, f64), (width, depth, brim): (f64, f64, f64)) -> Polygon {
    let (left, front) = (x - brim, y - brim);
    let (right, back) = (x + width + brim, y + depth + brim);
    Polygon {
        points: vec![
            Point2::from_mm(left, front),
            Point2::from_mm(right, front),
            Point2::from_mm(right, back),
            Point2::from_mm(left, back),
        ],
    }
}

/// Whether two layers' tops are one.
pub(crate) fn same_top(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPSILON
}

/// How many tool changes a print's orders make.
pub(crate) fn changes(orders: &[Vec<usize>]) -> usize {
    let mut held = None;
    let mut count = 0;
    for tool in orders.iter().flatten() {
        count += usize::from(held.is_some_and(|held| held != *tool));
        held = Some(*tool);
    }
    count
}
