//! An outgoing tool cooled over the prime tower before it is put away, on a
//! tool changer (the Snapmaker U1): `enable_pre_heating` together with
//! `ooze_prevention` and the filament's `filament_pre_cooling_temperature`
//! (WipeTower2.cpp `tower_precool_target`, `toolchange_Unload`,
//! `precool_travel_moves`; GCode.cpp `OozePrevention::tower_precool`).
//!
//! Once it is at the tower the tool is told to cool, rams its filament, and
//! goes to and fro over the row it rammed until the nozzle has had the time
//! to cool: the difference by `hotend_cooling_rate`, no longer than
//! `tower_precool_max_time`, and the filament's own
//! `filament_ramming_travel_time`. The standby temperature still follows as
//! it is put away, and it is heated again ahead of its next turn as ever.
//!
//! Bambu Lab's printers of two nozzles have a pass of their own
//! (`pre_heating`).

use std::io::{self, Write as _};

use edge_config::{ConfigError, Settings};
use edge_geom::Point2;

use crate::{Writer, distance, settings::PrintSettings};

/// How a filament's tool cools over the tower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TowerCooling {
    /// The temperature it is to cool to (`filament_pre_cooling_temperature`).
    pub target: f64,
    /// How fast its nozzle cools, in degrees a second
    /// (`hotend_cooling_rate`); 0 for not known: no time is worked out.
    pub rate: f64,
    /// The longest time worked out from it, in seconds
    /// (`tower_precool_max_time`); 0 for none.
    pub longest: f64,
    /// More of it, in seconds (`filament_ramming_travel_time`).
    pub travel: f64,
    /// How fast the first layer travels, in mm a second.
    pub first_travel: f64,
}

/// Whether the printer is one whose tools may cool over its tower: a nozzle
/// for each filament, the reference's own tower, and not Bambu Lab's
/// (PrintConfig.cpp `tower_precool_printer`, `has_virtual_tools`).
fn has_tools(settings: &Settings, bambu: bool) -> Result<bool, ConfigError> {
    let nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    Ok(!bambu
        && nozzles > 1
        && !any_head(settings)?
        && settings.flag("single_extruder_multi_material")? != Some(true)
        && settings.text("wipe_tower_type") != Some("type1"))
}

/// Whether the printer has more tools than heads, and itself picks the head
/// that serves each at its change (PrintConfig.cpp `virtual_tool_count`).
pub(crate) fn any_head(settings: &Settings) -> Result<bool, ConfigError> {
    let count = |key: &str| settings.texts(key).map_or(0, <[String]>::len);
    let heads = count("nozzle_diameter");
    Ok(heads > 1
        && count("physical_extruder_map") > heads
        && settings.flag("single_extruder_multi_material")? != Some(true))
}

/// The `index`th filament's entry of a list, or the first (as Config.hpp
/// `ConfigOptionVector::get_at`).
fn entry(settings: &Settings, key: &str, index: usize) -> Result<Option<f64>, ConfigError> {
    Ok(settings
        .floats(key)?
        .and_then(|values| values.get(index).or(values.first()).copied().flatten()))
}

impl TowerCooling {
    /// A filament's; none where its tool does not cool over the tower.
    /// `settings` are laid out for the filament, `kept_cooler` says that
    /// idle tools are (`ooze_prevention`, where it is followed).
    pub(crate) fn from_settings(
        settings: &Settings,
        index: usize,
        bambu: bool,
        kept_cooler: bool,
        first_travel: f64,
    ) -> Result<Option<Self>, ConfigError> {
        if !kept_cooler
            || settings.flag("enable_pre_heating")? != Some(true)
            || settings.flag("enable_prime_tower")? != Some(true)
            || !has_tools(settings, bambu)?
        {
            return Ok(None);
        }
        let own = |key| Ok::<_, ConfigError>(entry(settings, key, index)?.unwrap_or(0.0));
        // With neither, nothing would heat the tool again.
        let delta = settings.float("standby_temperature_delta")?.unwrap_or(-5.0);
        let target = own("filament_pre_cooling_temperature")?;
        if target <= 0.0 || (delta == 0.0 && own("idle_temperature")? <= 0.0) {
            return Ok(None);
        }
        let rates = settings.floats("hotend_cooling_rate")?.unwrap_or_default();
        let rate = match rates.len() {
            // The reference's default.
            0 => 2.0,
            count => rates[edge_config::variants::extruder_entry(
                |key| settings.texts(key).unwrap_or_default(),
                count,
                index,
            )]
            .unwrap_or(0.0),
        };
        Ok(Some(Self {
            target,
            rate: rate.max(0.0),
            longest: settings
                .float("tower_precool_max_time")?
                .unwrap_or(15.0)
                .max(0.0),
            travel: own("filament_ramming_travel_time")?.max(0.0),
            first_travel,
        }))
    }

    /// How long the nozzle needs from `from` to `to` degrees, and how much
    /// of that it is given (`tower_precool_dwell`).
    fn time(&self, from: f64, to: f64) -> (f64, f64) {
        if self.rate <= 0.0 || self.longest <= 0.0 {
            return (0.0, 0.0);
        }
        let needed = ((from - to) / self.rate).max(0.0);
        (needed, needed.min(self.longest))
    }
}

/// What the person is to be told of it: that it cannot be done as set, or
/// that a filament is not given the time it needs (Print.cpp `validate`).
/// `filaments` are those the print uses, from 0, `tower` whether it has a prime
/// tower.
pub fn notes(
    settings: &Settings,
    filaments: &[usize],
    tower: bool,
) -> Result<Vec<String>, ConfigError> {
    let mut notes = Vec::new();
    let bambu = PrintSettings::is_bambu(settings);
    if settings.flag("enable_pre_heating")? != Some(true)
        || filaments.len() < 2
        || !has_tools(settings, bambu)?
    {
        return Ok(notes);
    }
    let mut wanted = Vec::new();
    for filament in filaments {
        if entry(settings, "filament_pre_cooling_temperature", *filament)?.unwrap_or(0.0) > 0.0 {
            wanted.push(*filament);
        }
    }
    let kept_cooler = settings.flag("ooze_prevention")? == Some(true);
    if !wanted.is_empty() && !(kept_cooler && tower) {
        let missing = match (kept_cooler, tower) {
            (false, false) => "ooze_prevention and a prime tower",
            (false, true) => "ooze_prevention",
            _ => "a prime tower",
        };
        notes.push(format!(
            "enable_pre_heating: the outgoing tool is not cooled over the prime tower without {missing}"
        ));
        return Ok(notes);
    }
    for filament in wanted {
        let own = PrintSettings::for_filament(settings, filament)?;
        let Some(cooling) = own.tower_cooling else {
            continue;
        };
        let most = [own.nozzle_temperature, own.nozzle_temperature_initial_layer]
            .into_iter()
            .filter_map(|from| {
                let to = own.cooled_over_tower(from, false)?;
                Some((from, cooling.time(from, to)))
            })
            .max_by(|a, b| a.1.0.total_cmp(&b.1.0));
        if let Some((from, (needed, given))) = most
            && needed > given + 0.05
        {
            notes.push(format!(
                "tower_precool_max_time: filament {} needs about {needed:.0} s to cool from {from:.0} °C over the prime \
                 tower at hotend_cooling_rate; it is given {given:.0} s, so its tool may be put away hotter than set",
                filament + 1
            ));
        }
    }
    Ok(notes)
}

impl PrintSettings {
    /// What a tool that prints at `print` waits its turn at: its
    /// filament's own idle temperature where it has one, else cooler by the
    /// difference; 0, switched off, once it is `done`; none where it is left
    /// as it is (GCode.cpp `OozePrevention::standby_temperature`), as every
    /// tool is where the printer picks the head: the one put down may be on
    /// the head the next prints with.
    pub(crate) fn standby(&self, print: f64, done: bool) -> Option<f64> {
        if self.any_head {
            return None;
        }
        match (self.standby_temperature_delta, self.idle_temperature) {
            (None, None) => None,
            _ if done => Some(0.0),
            (_, Some(idle)) => Some(idle),
            (Some(delta), None) if delta != 0.0 => Some((print + delta).max(0.0)),
            (Some(_), None) => None,
        }
    }

    /// What it is told to cool to over the tower: never below what it
    /// waits at, so that the standby temperature after it is no higher;
    /// none where that is no cooler than it prints at.
    fn cooled_over_tower(&self, print: f64, done: bool) -> Option<f64> {
        let own = self.tower_cooling?;
        let to = own.target.max(self.standby(print, done)?);
        (to < print).then_some(to)
    }
}

/// A tool about to cool over the tower.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cooling {
    to: f64,
    /// For how long it stays, in seconds, and how fast it may move, in mm a
    /// second.
    seconds: f64,
    speed: f64,
}

impl Cooling {
    /// Whether the tool goes to the tower for this alone.
    pub(crate) fn stays(&self) -> bool {
        self.seconds > 0.0
    }
}

impl Writer<'_> {
    /// Whether and how the tool in hand cools over the tower before it is
    /// put away: `print` is what it prints at, `done` whether it is not
    /// needed again, which leaves out the time worked out (it is switched
    /// off after the change). Not as the reference where the standby
    /// temperature is no cooler than the tool prints at: it still has the
    /// tool go to and fro for the filament's travel time, uncooled.
    pub(crate) fn tower_cooling(&self, print: f64, done: bool) -> Option<Cooling> {
        let s = self.settings;
        let own = s.tower_cooling?;
        let to = s.cooled_over_tower(print, done)?;
        let worked_out = if done { 0.0 } else { own.time(print, to).1 };
        Some(Cooling {
            to,
            seconds: worked_out + own.travel,
            speed: if worked_out > 0.0 && self.state.first_layer {
                s.travel_speed.min(own.first_travel)
            } else {
                s.travel_speed
            },
        })
    }

    /// Tells it to cool, once it is still, so that it does not on its way
    /// to the tower. The line's `cooldown` has it taken out again where the
    /// tool is wanted too soon.
    pub(crate) fn cool_at_tower(&mut self, tool: usize, cooling: &Cooling) -> io::Result<()> {
        writeln!(self.out, "M400")?;
        let after = " ; set nozzle temperature ;cooldown tower pre-cool";
        let line = self.heat(cooling.to, tool, false, after);
        self.out.extend_from_slice(line.as_bytes());
        Ok(())
    }

    /// To and fro between where the nozzle is and `far` until its time is
    /// up, ending where it started: at most twenty times, slower where the
    /// row is short for the time (MinLayerTimePause.hpp `shuttle`). Never
    /// faster than it may move, as the reference is for a time too short to
    /// go there and back in.
    pub(crate) fn stay_over_tower(
        &mut self,
        [from, far]: [Point2; 2],
        cooling: &Cooling,
    ) -> io::Result<()> {
        let length = distance(from, far);
        if !cooling.stays() || length < 1.0 {
            return Ok(());
        }
        let fastest = cooling.speed.max(1.0);
        let passes = 2.0 * (cooling.seconds * fastest / (2.0 * length)).floor();
        let passes = passes.clamp(2.0, 20.0);
        let speed = (passes * length / cooling.seconds).min(fastest);
        writeln!(self.out, "; tower pre-cool travel")?;
        for pass in 0..passes as usize {
            let to = if pass % 2 == 0 { far } else { from };
            self.go(to, None, speed, length)?;
        }
        Ok(())
    }
}
