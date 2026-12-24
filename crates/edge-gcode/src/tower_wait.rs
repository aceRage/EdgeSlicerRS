//! A new tool's temperature waited for beside the prime tower
//! (`wait_for_temp_on_wipe_tower`), not at the change: its target is set
//! ahead of the change, so that it heats on the way, and what oozes from it
//! lands next to the tower (WipeTower2.cpp `toolchange_Change`,
//! `wait_for_temp_park_x`, `wait_for_temp_on_tower`; GCode.cpp
//! `set_extruder`, `defer_temp_wait`).

use std::io;

use edge_geom::{Point2, scaled, unscaled};

use crate::{Writer, distance, pause::inside, settings::PrintSettings};

/// How far beside the tower the nozzle waits, in mm, and the least where
/// the bed's edge is nearer than that.
const BESIDE: f64 = 2.0;
const LEAST_BESIDE: f64 = 0.5;

impl PrintSettings {
    /// Whether the nozzle may be at `p`, in mm: over the bed, clear of what
    /// the printer keeps free.
    pub fn over_bed(&self, p: [f64; 2]) -> bool {
        let within = |[min_x, min_y, max_x, max_y]: [f64; 4]| {
            (min_x..=max_x).contains(&p[0]) && (min_y..=max_y).contains(&p[1])
        };
        self.bed.is_none_or(within)
            && (self.bed_outline.len() < 3 || inside(&self.bed_outline, p))
            && !self.bed_exclusions.iter().any(|kept| within(*kept))
    }
}

/// Where the nozzle waits for a tool that starts at `at`, on a tower whose
/// wall and brim reach from `left` to `right` on the layer: beside it on
/// the nearer side, as far off as the bed lets it be, or on the other side;
/// none where neither has room. On a turned tower `left` and `right` are
/// measured along the way its rows run, and it waits along that way.
pub(crate) fn beside(s: &PrintSettings, at: Point2, [left, right]: [f64; 2]) -> Option<Point2> {
    let (at_x, at_y) = (unscaled(at.x), unscaled(at.y));
    let (sin, cos) = (s.tower_turned).map_or((0.0, 1.0), |(angle, _)| angle.sin_cos());
    let x = match s.tower_turned {
        Some(_) => at_x * cos + at_y * sin,
        None => at_x,
    };
    let there = |to: f64| match s.tower_turned {
        Some(_) => [at_x + (to - x) * cos, at_y + (to - x) * sin],
        None => [to, at_y],
    };
    let on_left = x < (left + right) / 2.0;
    // `off` mm clear of the tower on its left or its right.
    let clear = |on_left: bool, off: f64| if on_left { left - off } else { right + off };
    let fits = |x: f64| s.over_bed(there(x));
    let near = clear(on_left, BESIDE);
    let limit = clear(on_left, LEAST_BESIDE);
    let far = clear(!on_left, BESIDE);
    let found = if fits(near) {
        near
    } else if fits(limit) {
        // The bed's edge by halving: it may be round.
        let (mut on, mut off) = (limit, near);
        for _ in 0..8 {
            let middle = (on + off) / 2.0;
            if fits(middle) {
                on = middle;
            } else {
                off = middle;
            }
        }
        on
    } else if fits(far) {
        far
    } else {
        return None;
    };
    let [x, y] = there(found);
    Some(Point2 {
        x: scaled(x),
        y: if s.tower_turned.is_some() {
            scaled(y)
        } else {
            at.y
        },
    })
}

impl Writer<'_> {
    /// Whether the wait for the tool about to be taken up is made at the
    /// tower: where it has a block there to lay.
    pub(crate) fn waits_at_tower(&self, to: usize, has_block: bool) -> bool {
        self.all[to].wait_at_tower && has_block
    }

    /// Nothing is pulled back out of a tool on its way to the wait, no more
    /// than pushed: Klipper stops the print at any move of the filament in
    /// a nozzle too cold for it. The reference pulls a tool back that is
    /// taken up for the first time.
    pub(crate) fn hold_filament(&mut self) {
        if self.state.waits_at_tower && !self.state.retracted {
            self.state.retracted = true;
            self.state.retracted_length = 0.0;
        }
    }

    /// The new tool heated on its way: its target ahead of the change.
    pub(crate) fn heat_on_the_way(&mut self, to: usize, layer: usize) {
        let temperature = self.tower_wait_temperature(to, layer);
        if temperature > 0.0 {
            let line = self.heat(temperature, to, false, " ; set nozzle temperature");
            self.out.extend_from_slice(line.as_bytes());
        }
    }

    /// Waits for the tool just taken up, beside the tower at the height it
    /// is at, and goes back to where it was going to start, `at`. Before
    /// anything is pushed out of it. At a tower interface it is the
    /// temperature of that which is waited for (WipeTower2.cpp
    /// `emit_planned_tool_change`, `wait_for_temp`).
    pub(crate) fn wait_at_tower(
        &mut self,
        at: Point2,
        sides: Option<[f64; 2]>,
        layer: usize,
        interface: Option<f64>,
    ) -> io::Result<()> {
        let s = self.settings;
        let temperature =
            interface.unwrap_or_else(|| self.tower_wait_temperature(self.state.tool, layer));
        if temperature <= 0.0 {
            self.release_filament();
            return Ok(());
        }
        let park = sides.and_then(|sides| beside(s, at, sides));
        if let Some(park) = park {
            self.glide_to(park)?;
        }
        self.sync_planner()?;
        // For the tool in use, which it does not name.
        let word = if s.reprap { "G10" } else { "M109" };
        self.out.extend_from_slice(
            format!("{word} S{temperature:.0} ; _WAIT_FOR_TEMP_ON_WIPE_TOWER\n").as_bytes(),
        );
        if s.reprap {
            self.out
                .extend_from_slice(b"M116 ; wait for temperature to be reached\n");
        }
        if park.is_some() {
            self.glide_to(at)?;
        }
        self.release_filament();
        Ok(())
    }

    /// The end of [`Self::hold_filament`], with nothing to give back.
    fn release_filament(&mut self) {
        let state = &mut self.state;
        if state.retracted && state.retracted_length == 0.0 && state.restart_extra == 0.0 {
            state.retracted = false;
        }
    }

    /// Straight across at the height the nozzle is at, as the tower's own
    /// writer goes.
    fn glide_to(&mut self, to: Point2) -> io::Result<()> {
        let length = (self.state.position).map_or(0.0, |from| distance(from, to));
        self.go(to, None, self.settings.travel_speed, length)
    }

    /// The first layer's temperature there, and wherever the filament has
    /// none for the others.
    fn tower_wait_temperature(&self, tool: usize, layer: usize) -> f64 {
        match self.temperature(tool, layer == 0) {
            usual if usual > 0.0 => usual,
            _ => self.all[tool].nozzle_temperature_initial_layer,
        }
    }
}
