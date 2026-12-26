//! Laying a line contoured in height (`zaa_enabled`, `edge_contour`):
//! every move says the height it ends at, lays as much as the line is
//! tall there, and with `zaa_speed_scaling` goes as much slower as it is
//! thinner (GCode.cpp `_extrude`, its "ZAA" branches).
//!
//! The lines come contoured, with their heights by place
//! ([`edge_contour::Profile`]); which they are is given beside the
//! layers ([`Contours`]), and known here by where each is kept, as arcs
//! fitted ahead are. A contoured line is laid straight from point to
//! point: no arc can say a height on the way, and none is fitted to it;
//! nor is it thinned, its points being where its heights were taken.

use std::{collections::HashMap, io, sync::Arc};

use edge_contour::{LayerProfiles, Profile, speed};
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::Point2;

use crate::{Layer, Writer, address, distance};

/// What the lines contoured in height are laid by: for each of the
/// layers written, the profiles of its loops and paths (or nothing for
/// any layer, where none are). Whether a contoured move is slowed for
/// its height is the region's setting (`zaa_speed_scaling`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Contours<'a> {
    pub layers: &'a [&'a LayerProfiles],
}

/// The contoured line being laid.
#[derive(Clone, Debug)]
pub(crate) struct Laying {
    profile: Arc<Profile>,
    /// Whether the move being laid is contoured: a stretch of a wall laid
    /// over air is not, as the reference's overhang walls are paths of
    /// their own and never contoured.
    active: bool,
    /// The height that set the speed in force, in mm; 0 for none yet
    /// (`zaa_speed_h_ref`). And the speed it set, and the line's own
    /// speed it was worked from, in mm/s.
    set_for: f64,
    speed: f64,
    from: f64,
}

/// One contoured move, as [`Writer::lay`] writes it.
pub(crate) struct Contoured {
    /// The height it ends at, in mm above the bed.
    pub(crate) z: f64,
    /// How far the nozzle goes, the climb counted in, in mm.
    pub(crate) length: f64,
    /// What it lays, as a share of what it would at the layer's height.
    pub(crate) flow: f64,
    /// Its speed, in mm/s, where it is slowed for its height.
    pub(crate) speed: Option<f64>,
    /// The most it may go at, in mm/s, on a curved top.
    pub(crate) most: Option<f64>,
}

/// Whether a line of this role is laid by its contour.
fn contoured(role: Role) -> bool {
    matches!(
        role,
        Role::TopSolidInfill | Role::Ironing | Role::ExternalPerimeter | Role::Perimeter
    )
}

/// The contoured loops and paths of `parts`, by where they are kept;
/// `profiles` has an entry for each of `parts`, or none at all.
pub(crate) fn kept(
    parts: &[Layer<'_>],
    profiles: &[&LayerProfiles],
) -> HashMap<usize, Arc<Profile>> {
    let mut kept = HashMap::new();
    for (part, profiles) in parts.iter().zip(profiles) {
        for (wall, profile) in part.loops.iter().zip(&profiles.loops) {
            if let Some(profile) = profile {
                kept.insert(address(wall), profile.clone());
            }
        }
        for (path, profile) in part.paths.iter().zip(&profiles.paths) {
            if let Some(profile) = profile {
                kept.insert(address(path), profile.clone());
            }
        }
    }
    kept
}

impl Writer<'_> {
    /// Makes the loop or path kept at `key` the line being laid, as
    /// contoured where it is; nothing is contoured once it is done.
    pub(crate) fn contour(&mut self, key: Option<usize>) {
        self.state.contour = key
            .and_then(|key| self.contoured.get(&key))
            .map(|profile| Laying {
                profile: profile.clone(),
                active: false,
                set_for: 0.0,
                speed: 0.0,
                from: 0.0,
            });
    }

    /// Whether the line being laid is contoured.
    pub(crate) fn contouring(&self) -> bool {
        self.state.contour.is_some()
    }

    /// Readies the move about to be laid in `role`: contoured or not.
    pub(crate) fn contour_role(&mut self, role: Role) {
        if let Some(laying) = &mut self.state.contour {
            laying.active = contoured(role) || laying.profile.as_curved().is_some();
        }
    }

    /// The height of the contoured line at `point`, in mm above the bed,
    /// where the move being laid is contoured (the layer's top, plus
    /// the profile there: GCode.cpp `zaa_base_z + z_at`).
    pub(crate) fn contour_height(&self, point: Point2) -> Option<f64> {
        let laying = self.state.contour.as_ref().filter(|laying| laying.active)?;
        Some(self.state.z + laying.profile.at(point))
    }

    /// The heights of the line being laid, where it is contoured: kept
    /// with the path a wipe would go back along.
    pub(crate) fn contour_profile(&self) -> Option<Arc<Profile>> {
        self.state
            .contour
            .as_ref()
            .map(|laying| laying.profile.clone())
    }

    /// The height word for a wipe move to `to` over a contoured line,
    /// `heights` being the line's: its own height there, as it was laid.
    /// As the reference does since aceRage/EdgeSlicer#974 (GCode.cpp
    /// `Wipe::wipe`, `wipe_heights`): before it the wipe kept the height
    /// the line ended at, X and Y alone, and over a line that came down
    /// to its end went back up the slope that much below it, through
    /// what it had just laid. Nothing for a line laid flat.
    pub(crate) fn wipe_height(&mut self, heights: Option<&Profile>, to: Point2) -> String {
        let Some(heights) = heights else {
            return String::new();
        };
        let z = self.state.z + heights.at(to);
        self.state.height = Some(z);
        format!(" Z{z:.3}")
    }

    /// The height word that takes the nozzle back up to the layer's top
    /// where a contoured wall left it lower, for a move in over the walls
    /// beside it, which are laid at that height or above it.
    pub(crate) fn up_to_layer(&mut self) -> String {
        match self.state.height {
            Some(height) if self.contouring() && height < self.state.z => {
                self.state.height = Some(self.state.z);
                format!(" Z{:.3}", self.state.z)
            }
            _ => String::new(),
        }
    }

    /// The height a travel to `to` arrives at before it extrudes: the
    /// contoured line's own there where it starts one, else the layer's.
    pub(crate) fn arrival_height(&self, to: Point2) -> f64 {
        match &self.state.contour {
            Some(laying) => self.state.z + laying.profile.at(to),
            None => self.state.z,
        }
    }

    /// The move from `from` to `to`, `length` mm across the bed, in
    /// `role` with `flow` at `own` mm/s, on the contoured line being
    /// laid; none where it is not contoured. `mm3_per_mm` is what the
    /// line lays a mm at the layer's height, every flow ratio counted in.
    pub(crate) fn contour_on(
        &mut self,
        (from, to): (Point2, Point2),
        role: Role,
        flow: &Flow,
        own: f64,
        length: f64,
        mm3_per_mm: f64,
    ) -> Option<Contoured> {
        let scaling = self.settings.contour_speed;
        let max_volumetric = self.settings.most_melted(flow);
        let base = self.state.z;
        let laying = self.state.contour.as_mut().filter(|laying| laying.active)?;
        let (start, end) = (laying.profile.at(from), laying.profile.at(to));
        if let Some(curved) = laying.profile.as_curved() {
            // Where it lies says nothing of how tall it is.
            return Some(Contoured {
                z: base + end,
                length: length.hypot(end - start),
                flow: 0.5 * (laying.profile.flow_at(from) + laying.profile.flow_at(to)),
                speed: None,
                most: Some(curved.speed),
            });
        }
        // "The local layer height varies ALONG the segment. Using the end
        // point's height alone (upstream does) mis-extrudes every Z
        // transition by half the step": the trapezoid mean.
        let mean = 0.5 * (start + end);
        let height = flow.height;
        let ratio = speed::flow_ratio(role == Role::Ironing, height, mean);
        let mut slowed = None;
        // Not ironing, whose flow is not changed for its height. Not as
        // the reference, which scales ironing's speed too (GCode.cpp
        // `_extrude`, `zaa_speed_scaling` applies to every contoured
        // path) by its height over the ironing line's own, a few
        // thousandths of a mm (Fill.cpp `make_ironing`,
        // `extrusion_height`): where the surface is a hair below the
        // layer's top, ironing drops to 10 mm/s.
        if scaling && role != Role::Ironing {
            // A new speed of the line's own throws out the one in force
            // ("the base feed rate just changed, so any scaled F in force
            // is stale").
            if laying.from != own {
                laying.from = own;
                laying.set_for = 0.0;
                laying.speed = own;
            }
            let local = height + mean;
            if !speed::keeps(laying.set_for, local) {
                let scaled = speed::speed(own, height, local, max_volumetric, mm3_per_mm * ratio);
                if scaled > 0.0 {
                    laying.speed = scaled;
                }
                laying.set_for = local;
            }
            slowed = Some(laying.speed);
        }
        let z = base + end;
        Some(Contoured {
            z,
            length: length.hypot(end - start),
            flow: ratio,
            speed: slowed,
            most: None,
        })
    }

    /// Whether a line is one of a curved top's.
    pub(crate) fn is_curved(&self, path: &ExtrusionPath) -> bool {
        let kept = self.contoured.get(&address(path));
        kept.is_some_and(|profile| profile.as_curved().is_some())
    }

    /// The curved top's line being laid, if it is one.
    pub(crate) fn on_curve(&self) -> Option<Arc<Profile>> {
        (self.contour_profile()).filter(|profile| profile.as_curved().is_some())
    }

    /// The way to a line of a curved top (`curved_tops_travel_to`); whether
    /// it is one. The nozzle stands on lines laid moments ago: the filament
    /// is pulled back and wiped along the last of them at its own heights;
    /// then it goes straight up, clear of the whole surface, straight
    /// across, and straight down onto the line. No other lift, and no way
    /// round walls, which would go at the layer's height.
    pub(crate) fn curved_travel(&mut self, to: Point2) -> io::Result<bool> {
        let Some(profile) = self.on_curve() else {
            return Ok(false);
        };
        let target = self.state.z + profile.at(to);
        if self.state.position == Some(to) {
            self.straight_to(target)?;
            return Ok(true);
        }
        let s = self.settings;
        let safe = self.state.z + profile.as_curved().map_or(0.0, |curved| curved.safe);
        let limit = self.limit;
        let acceleration = if s.default_acceleration > 0.0 {
            limit.map_or(s.travel_acceleration, |limit| {
                s.travel_acceleration.min(limit.acceleration.round())
            })
        } else {
            0.0
        };
        let jerk = s.jerks.map_or(0.0, |jerks| {
            let limit = limit.filter(|_| !s.bambu);
            limit.map_or(jerks.travel, |limit| jerks.travel.min(limit.speed))
        });
        self.accelerate_and_jerk(true, acceleration, jerk)?;
        self.retract(false)?;
        self.state.pending_lift = None;
        self.state.wipe_path.clear();
        self.state.wipe_heights = None;
        self.state.routing.passed();
        self.up_to(safe)?;
        self.flush_labels()?;
        let length = self.state.position.map_or(0.0, |from| distance(from, to));
        self.go(to, None, self.travel_speed(), length)?;
        self.straight_to(target)?;
        Ok(true)
    }

    /// Off the last line of a curved top (`curved_tops_exit_lift`): the
    /// high part of the surface may be under the head, so whatever comes
    /// next starts from over it, and goes straight.
    pub(crate) fn leave_curve(&mut self) -> io::Result<()> {
        let Some(profile) = self.on_curve() else {
            return Ok(());
        };
        let Some(curved) = profile.as_curved().filter(|curved| curved.last) else {
            return Ok(());
        };
        let safe = self.state.z + curved.safe;
        self.retract(false)?;
        self.state.pending_lift = None;
        self.state.wipe_path.clear();
        self.state.wipe_heights = None;
        self.up_to(safe)?;
        self.state.routing.straight_once = true;
        Ok(())
    }

    /// What is written before a curved top's first line.
    pub(crate) fn curve_comment(&mut self) {
        if let Some(profile) = self.on_curve() {
            let comment = profile.as_curved().map_or("", |curved| &curved.comment);
            self.out.extend_from_slice(comment.as_bytes());
        }
    }

    fn up_to(&mut self, z: f64) -> io::Result<()> {
        match self.state.height {
            Some(height) if height >= z - 1e-4 => Ok(()),
            _ => self.straight_to(z),
        }
    }
}
