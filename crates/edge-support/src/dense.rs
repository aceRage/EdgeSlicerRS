//! What the dense layers of supports are laid in
//! (`support_interface_pattern`), and their tops ironed (`support_ironing`):
//! SupportParameters.hpp, SupportCommon.cpp `generate_support_toolpaths` and
//! TreeSupport.cpp `generate_toolpaths`. Each part's dense layers go by its
//! own settings.

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, scaled};
use edge_infill::DensePattern;

use crate::{Laid, SupportError, SupportSettings, fill, settings::Style};

/// The lines of dense layers (`support_interface_pattern`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InterfacePattern {
    /// Straight lines, or loops where the part rests on them without a gap.
    #[default]
    Auto,
    Rectilinear,
    /// Straight lines that run across those of the dense layer beneath.
    Interlaced,
    Grid,
    Concentric,
    SpiralInset,
}

impl InterfacePattern {
    /// None for a name the reference does not know either.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "auto" => Self::Auto,
            "rectilinear" => Self::Rectilinear,
            "rectilinear_interlaced" => Self::Interlaced,
            "grid" => Self::Grid,
            "concentric" => Self::Concentric,
            "spiralinset" => Self::SpiralInset,
            _ => return None,
        })
    }
}

/// How the top of a support is ironed (`support_ironing_*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SupportIroning {
    /// Lines run in loops (`support_ironing_pattern` "concentric").
    pub loops: bool,
    /// How much of a dense line's height an ironing line is.
    pub flow: f64,
    pub spacing: f64,
    /// How far the lines keep off the edge of what is ironed.
    pub inset: f64,
    /// How far they are turned from the dense lines, in degrees.
    pub direction: f64,
}

impl SupportSettings {
    /// The gap between the lines of the dense layers at a support's top:
    /// none where they are ironed (`top_interface_spacing`).
    ///
    /// For the older trees the reference says so too (TreeSupport.cpp, at
    /// their ironing) but reads the gap as it is set, and irons over it.
    pub(crate) fn top_gap(&self) -> f64 {
        match self.ironing {
            Some(_) => 0.0,
            None => self.interface_spacing,
        }
    }

    /// The way the lines of dense layers run, in degrees, on the `turn`th
    /// of them (`support_interface_angle`): across the body's; half way
    /// between for a snug support's where straight lines are asked for by
    /// name; by turns to either side of that for interlaced ones; and along
    /// the body's for a grid, which has some of both.
    pub(crate) fn dense_angle(&self, turn: usize) -> f64 {
        self.angle
            + match self.interface_pattern {
                InterfacePattern::Rectilinear if self.snug && self.style == Style::Normal => 45.0,
                InterfacePattern::Interlaced if turn % 2 == 1 => 135.0,
                InterfacePattern::Interlaced => 45.0,
                InterfacePattern::Grid => 0.0,
                _ => 90.0,
            }
    }

    /// The way the topmost dense layer runs as the woven ones under it have
    /// it (`interlock_angle`).
    pub(crate) fn woven_across(&self) -> f64 {
        match self.interface_pattern {
            InterfacePattern::Interlaced => self.angle + 90.0,
            _ => self.dense_angle(0),
        }
    }

    /// Whether the part rests right on the dense layers
    /// (Slicing.cpp `zero_gap_interface_top`, `zero_gap_interface_bottom`).
    fn touches(&self) -> bool {
        match (self.interface_top_layers, self.interface_bottom_layers) {
            (0, 0) => false,
            (0, _) => self.top_z_distance == 0.0 || self.bottom_z_distance == 0.0,
            _ => self.top_z_distance == 0.0,
        }
    }

    /// What dense layers are filled with (`contact_fill_pattern`), the
    /// lines of one being `spacing` mm wide. A support's feet go by the gap
    /// between the lines of its top, unless it has no dense top.
    fn dense_lines(&self, spacing: f64) -> Result<DensePattern, Laid> {
        match self.interface_pattern {
            InterfacePattern::Grid => Ok(DensePattern::Grid),
            InterfacePattern::Concentric => Ok(DensePattern::Loops),
            InterfacePattern::SpiralInset => Ok(DensePattern::Spiral),
            InterfacePattern::Auto if self.touches() => Ok(DensePattern::Loops),
            InterfacePattern::Interlaced => Err(Laid::Swept),
            InterfacePattern::Auto | InterfacePattern::Rectilinear => {
                let gap = match self.interface_top_layers {
                    0 => self.bottom_interface_spacing,
                    _ => self.top_gap(),
                };
                match spacing / (spacing + gap) > 0.95 {
                    true => Err(Laid::Swept),
                    false => Err(Laid::Open),
                }
            }
        }
    }
}

/// Fills `areas`, the `turn`th dense layer, by the settings `own`, its lines
/// `gap` mm apart from edge to edge.
pub(crate) fn lay(
    areas: &[ExPolygon],
    own: &SupportSettings,
    gap: f64,
    turn: usize,
    flow: &Flow,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let spacing = flow.spacing + gap;
    lay_along(areas, own, spacing, own.dense_angle(turn), flow, paths)
}

/// The same with its lines `spacing` mm from middle to middle, at `angle`
/// degrees.
pub(crate) fn lay_along(
    areas: &[ExPolygon],
    own: &SupportSettings,
    spacing: f64,
    angle: f64,
    flow: &Flow,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let role = Role::SupportInterface;
    match own.dense_lines(flow.spacing) {
        Err(laid) => fill(areas, spacing, angle, role, flow, laid, paths),
        Ok(pattern) => {
            let density = flow.spacing / spacing;
            for area in edge_clip::union_ex(areas)? {
                let lines = edge_infill::support_pattern(
                    &area,
                    flow,
                    density,
                    angle.to_radians(),
                    pattern,
                )?;
                paths.extend(lines.into_iter().map(|points| path(points, role, *flow)));
            }
            Ok(())
        }
    }
}

/// Irons `areas`, the top of the `turn`th dense layer, by the settings
/// `own`, but for what lies under the support's next layer, `above`. `flow`
/// is a dense line's of the plate's own: ironing lines are `spacing` apart
/// whoever lays them, so that a wider or higher line would only be more
/// plastic on the top.
///
/// Not as the reference, which gives its fill the layer's number, so that
/// on every other layer the lines are a quarter turn off the direction set.
pub(crate) fn iron(
    areas: &[ExPolygon],
    above: &[ExPolygon],
    own: &SupportSettings,
    turn: usize,
    flow: &Flow,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let Some(ironing) = own.ironing.filter(|_| !areas.is_empty()) else {
        return Ok(());
    };
    let mut open = edge_clip::union_ex(areas)?;
    if !above.is_empty() {
        open = edge_clip::difference(&open, &edge_clip::union_ex(above)?)?;
    }
    if ironing.inset > 0.0 {
        open = edge_clip::offset(&open, -scaled(ironing.inset), Join::MITER)?;
    }
    let flow = Flow::new(flow.width, flow.height * ironing.flow, flow.nozzle_diameter)?;
    let angle = (own.dense_angle(turn) + ironing.direction).to_radians();
    for area in &open {
        let lines = edge_infill::iron_support(area, ironing.spacing, angle, ironing.loops)?;
        let role = Role::SupportIroning;
        paths.extend(lines.into_iter().map(|points| path(points, role, flow)));
    }
    Ok(())
}

fn path(points: Vec<Point2>, role: Role, flow: Flow) -> ExtrusionPath {
    ExtrusionPath {
        points,
        role,
        flow,
        in_turn: false,
        part: 0,
    }
}

/// What a support has on a layer, for the number of its dense layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Has {
    Nothing,
    /// Its body alone.
    Body,
    /// Of dense layers the topmost alone.
    Contact,
    Dense,
}

/// The numbers of the dense layers of `layers`, each group's settings in
/// `settings`: all the same where none turns by them.
pub(crate) fn turns(
    settings: &[SupportSettings],
    raft: Option<&crate::Raft>,
    count: usize,
    has: impl Fn(usize) -> Result<Has, SupportError>,
) -> Result<Vec<usize>, SupportError> {
    if (settings.iter()).all(|own| own.interface_pattern != InterfacePattern::Interlaced) {
        return Ok(vec![0; count]);
    }
    let layers = (0..count).map(has).collect::<Result<Vec<_>, _>>()?;
    Ok(numbered(layers.into_iter(), raft.map_or(0, in_raft)))
}

/// How many dense layers of a raft lie under its contact layer.
pub(crate) fn in_raft(raft: &crate::Raft) -> usize {
    (raft.layers.len() - 1).saturating_sub(raft.base)
}

/// The number of each layer's dense layer, by which its lines turn
/// (SupportCommon.cpp `generate_support_layers`, `interface_id`), `before`
/// of them in the raft: one more than the dense layers under it, but on a
/// layer with nothing else dense than a top one more than that of the layer
/// this one lies on.
pub(crate) fn numbered(layers: impl Iterator<Item = Has>, before: usize) -> Vec<usize> {
    let mut next = before;
    let mut under = None;
    layers
        .map(|has| {
            let own = match (has, under) {
                (Has::Contact, Some(under)) => under + 1,
                _ => next,
            };
            next += usize::from(has == Has::Dense);
            under = (has != Has::Nothing).then_some(own);
            own
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_top_alone_on_its_layer_runs_across_the_one_beneath() {
        use Has::{Body, Contact, Dense, Nothing};
        let layers = [
            Body, Dense, Dense, Contact, Nothing, Contact, Dense, Body, Contact,
        ];
        assert_eq!(numbered(layers.into_iter(), 0), [0, 0, 1, 2, 2, 2, 2, 3, 4]);
        assert_eq!(numbered([Body, Dense].into_iter(), 3), [3, 3]);
    }

    #[test]
    fn patterns_have_their_own_direction() {
        let with = |interface_pattern, snug| SupportSettings {
            interface_pattern,
            snug,
            angle: 10.0,
            ..SupportSettings::default()
        };
        let turns = |own: SupportSettings| [own.dense_angle(0), own.dense_angle(1)];
        use InterfacePattern::*;
        assert_eq!(turns(with(Auto, true)), [100.0, 100.0]);
        assert_eq!(turns(with(Rectilinear, false)), [100.0, 100.0]);
        assert_eq!(turns(with(Rectilinear, true)), [55.0, 55.0]);
        assert_eq!(turns(with(Interlaced, false)), [55.0, 145.0]);
        assert_eq!(turns(with(Grid, false)), [10.0, 10.0]);
        assert_eq!(with(Interlaced, false).woven_across(), 100.0);
    }

    #[test]
    fn loops_are_the_default_only_without_a_gap() {
        let with = |top_z_distance| SupportSettings {
            top_z_distance,
            ..SupportSettings::default()
        };
        assert_eq!(with(0.2).dense_lines(0.4), Err(Laid::Open));
        assert_eq!(with(0.0).dense_lines(0.4), Ok(DensePattern::Loops));
        let straight = SupportSettings {
            interface_pattern: InterfacePattern::Rectilinear,
            ..with(0.0)
        };
        assert_eq!(straight.dense_lines(0.4), Err(Laid::Open));
    }

    #[test]
    fn a_foots_lines_are_laid_as_the_tops_are() {
        let with = |interface_spacing, bottom_interface_spacing, interface_top_layers| {
            let own = SupportSettings {
                interface_spacing,
                bottom_interface_spacing,
                interface_top_layers,
                top_z_distance: 0.2,
                bottom_z_distance: 0.2,
                ..SupportSettings::default()
            };
            own.dense_lines(0.4)
        };
        // Whatever the gap between a foot's own is.
        assert_eq!(with(0.0, 0.5, 2), Err(Laid::Swept));
        assert_eq!(with(0.5, 0.0, 2), Err(Laid::Open));
        // But for a support that is dense at its foot alone.
        assert_eq!(with(0.5, 0.0, 0), Err(Laid::Swept));
        assert_eq!(with(0.0, 0.5, 0), Err(Laid::Open));
    }
}
