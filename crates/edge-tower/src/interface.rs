//! What is done where one material is purged onto a tower that holds
//! another, a tower interface (GCode/WipeTowerInterface.cpp, and
//! WipeTower2.cpp `plan_interfaces`, `interface_before_wipe`,
//! `interface_after_wipe`): the purge waits for a hotter nozzle, starts
//! outside the tower and runs in through a gap of the wall, or begins with
//! more filament pushed through the standing nozzle.

use edge_config::{ConfigError, Settings};
use edge_extrusion::{Flow, TowerStroke};
use edge_geom::{Point2, unscaled};

use crate::blocks::BandedChange;
use crate::{Change, TowerSettings, Wipe};

/// How many layers, the interface's own and those below it, have the gap
/// the run-in goes through (`GAP_LAYERS`).
pub(crate) const GAP_LAYERS: usize = 4;
/// What is pushed out before an interface beside the filament's own length,
/// in mm (`EXTRA_PRIME_BASE`), and how fast, in mm/s (`PRIME_FEEDRATE`).
pub(crate) const EXTRA_PRIME: f64 = 2.0;
pub(crate) const PRIME_SPEED: f64 = 100.0 / 60.0;

/// Which changes are interfaces (`wipe_tower_interface_trigger`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trigger {
    EveryChange,
    #[default]
    Material,
    Family,
}

/// What an interface needs to know of a filament.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    /// `filament_type`, trimmed and in capitals.
    pub name: String,
    /// `filament_is_support`.
    pub support: bool,
    /// What its purge there waits for (`filament_tower_interface_print_temp`,
    /// -1 for `nozzle_temperature_range_high`); none where that says
    /// nothing.
    pub temperature: Option<f64>,
    /// How far outside the tower it starts, in mm
    /// (`filament_tower_interface_pre_extrusion_dist`).
    pub distance: f64,
    /// How much more is pushed out first, in mm
    /// (`filament_tower_interface_pre_extrusion_length`).
    pub prime: f64,
}

/// The tower interface options of a process (`TowerInterface::Settings`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Interfaces {
    /// `wipe_tower_interface_temp`.
    pub heat: bool,
    /// `wipe_tower_interface_run_in`, with `wipe_tower_wall_gap`: the run-in
    /// crosses the wall only through a gap.
    pub run_in: bool,
    /// `wipe_tower_interface_extra_prime`.
    pub extra_prime: bool,
    pub trigger: Trigger,
    /// `enable_tower_interface_cooldown_during_tower`: the usual temperature
    /// goes back on as the purge starts, not after it.
    pub cooldown: bool,
    pub materials: Vec<Material>,
    /// The ground every nozzle reaches, as min x, min y, max x, max y, which
    /// a run-in keeps to (`shared_printable_box`).
    pub bed: Option<[f64; 4]>,
}

/// The material family `filament_type` belongs to (`material_family`): a
/// support's is one of its own.
fn family(name: &str, support: bool) -> String {
    let begins = |all: &[&str]| all.iter().any(|start| name.starts_with(start));
    let family = if name == "PVA" || name == "BVOH" {
        "PVA"
    } else if name == "PCTG" || begins(&["PET"]) {
        "PETG"
    } else if begins(&["PLA"]) {
        "PLA"
    } else if begins(&["ABS", "ASA"]) {
        "ABS"
    } else if begins(&["PA", "PPA"]) {
        "PA"
    } else if name == "PC" || begins(&["PC-", "PC/"]) {
        "PC"
    } else if begins(&["TPU", "TPE", "FLEX"]) {
        "TPU"
    } else {
        name.split('-').next().unwrap_or(name)
    };
    match support && family != "PVA" && family != "HIPS" {
        true => format!("SUPPORT-{family}"),
        false => family.to_owned(),
    }
}

impl Interfaces {
    pub fn from_settings(settings: &Settings, wall_gap: bool) -> Result<Self, ConfigError> {
        let on = |key: &str| Ok::<_, ConfigError>(settings.flag(key)? == Some(true));
        let mut own = Self {
            heat: on("wipe_tower_interface_temp")?,
            run_in: on("wipe_tower_interface_run_in")? && wall_gap,
            extra_prime: on("wipe_tower_interface_extra_prime")?,
            trigger: match settings.text("wipe_tower_interface_trigger") {
                Some("every_toolchange") => Trigger::EveryChange,
                Some("material_family_change") => Trigger::Family,
                _ => Trigger::Material,
            },
            cooldown: on("enable_tower_interface_cooldown_during_tower")?,
            ..Self::default()
        };
        if !own.any() {
            return Ok(own);
        }
        let texts = |key: &str| settings.texts(key).unwrap_or_default();
        let numbers = |key: &str| Ok::<_, ConfigError>(settings.floats(key)?.unwrap_or_default());
        let at = |list: &[Option<f64>], filament: usize, otherwise: f64| {
            (list.get(filament).or(list.first()).copied().flatten()).unwrap_or(otherwise)
        };
        let names = texts("filament_type");
        let supports = texts("filament_is_support");
        let temperatures = numbers("filament_tower_interface_print_temp")?;
        let high = numbers("nozzle_temperature_range_high")?;
        let distances = numbers("filament_tower_interface_pre_extrusion_dist")?;
        let primes = numbers("filament_tower_interface_pre_extrusion_length")?;
        own.materials = (0..texts("filament_colour").len().max(names.len()))
            .map(|filament| Material {
                name: (names.get(filament).or(names.first()))
                    .map(|name| name.trim().to_uppercase())
                    .unwrap_or_default(),
                support: (supports.get(filament).or(supports.first())).is_some_and(|v| v == "1"),
                temperature: Some(match at(&temperatures, filament, -1.0) {
                    -1.0 => at(&high, filament, 240.0),
                    set => set,
                })
                .filter(|temperature| *temperature > 0.0),
                distance: at(&distances, filament, 10.0).max(0.0),
                prime: at(&primes, filament, 0.0).max(0.0),
            })
            .collect();
        own.bed = shared_bed(settings)?;
        Ok(own)
    }

    pub fn any(&self) -> bool {
        self.heat || self.run_in || self.extra_prime
    }

    /// Whether `to` purged onto what `from` has laid is an interface
    /// (`triggers`).
    pub fn between(&self, from: usize, to: usize) -> bool {
        if !self.any() {
            return false;
        }
        let (Some(from), Some(to)) = (self.materials.get(from), self.materials.get(to)) else {
            return self.trigger == Trigger::EveryChange;
        };
        match self.trigger {
            Trigger::EveryChange => true,
            Trigger::Material => from.support != to.support || from.name != to.name,
            Trigger::Family => family(&from.name, from.support) != family(&to.name, to.support),
        }
    }

    /// How far outside the tower `filament`'s purge starts at an interface;
    /// none where it starts on it.
    pub(crate) fn distance(&self, filament: usize) -> Option<f64> {
        let distance = self.materials.get(filament)?.distance;
        (self.run_in && distance > 1e-4).then_some(distance)
    }

    /// The room the run-ins between `filaments` need on every side of the
    /// tower, in mm, its lines `line` wide (`run_in_reserve`).
    pub fn reserve(&self, filaments: &[usize], line: f64) -> f64 {
        let longest = (filaments.iter())
            .flat_map(|from| filaments.iter().map(move |to| (*from, *to)))
            .filter(|(from, to)| from != to && self.between(*from, *to))
            .filter_map(|(_, to)| self.distance(to))
            .fold(0.0, f64::max);
        match longest > 0.0 {
            true => longest + line / 2.0,
            false => 0.0,
        }
    }

    /// How much of `distance` out from `from` on the bed, `step` for each
    /// mm, stays where every nozzle reaches (`clamp_to_bed`).
    pub(crate) fn on_bed(&self, from: (f64, f64), step: (f64, f64), distance: f64) -> f64 {
        const NEAR: f64 = 1e-4;
        let Some([left, front, right, back]) = self.bed else {
            return distance;
        };
        let mut out = distance;
        for (at, step, low, high) in [(from.0, step.0, left, right), (from.1, step.1, front, back)]
        {
            if at < low - NEAR || at > high + NEAR {
                return 0.0;
            }
            if step > NEAR {
                out = out.min((high - at) / step);
            } else if step < -NEAR {
                out = out.min((low - at) / step);
            }
        }
        out.max(0.0)
    }
}

/// How the new nozzle of a change comes into the tower.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WayIn {
    /// Through the wall on the left, in the layer's own frame.
    pub from_left: bool,
    /// How far back the wall is open for it, in the layer's frame.
    pub gap: f64,
    /// How far in its rows start ([`TowerSettings::stagger_in`]).
    pub staggered: f64,
    /// It is purged onto another material.
    pub interface: bool,
    /// How far outside the wall the purge starts, in mm.
    pub run_in: Option<f64>,
}

/// The way in of a layer's `index`th change, whose block starts `taken` mm
/// back, or stands on its band as `banded` says: through the wall on the
/// side the ram ended nearer, level with where the ram's rows end
/// (`get_all_wall_skip_points`). An interface is not staggered, and there
/// is none on the tower's first layer (`plan_interfaces`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn way_in(
    settings: &TowerSettings,
    layer: usize,
    index: usize,
    change: &Change,
    planned: &crate::Planned,
    taken: f64,
    banded: Option<&BandedChange>,
    first_row: Option<f64>,
    span: f64,
) -> WayIn {
    let line = crate::WIDTH_TO_NOZZLE * settings.nozzle_diameter;
    let beads = settings.beads(change.old, change.filament);
    let ramless = change.ram.is_none();
    let from_left = {
        let (left, right) = (line / 2.0 + beads.ram, span - line / 2.0 - beads.ram);
        let reach = right - left;
        let end = if ramless || reach <= 1e-3 {
            left
        } else {
            let turns = (planned.ram_length / reach).floor();
            let over = planned.ram_length - turns * reach;
            if (turns as usize).is_multiple_of(2) {
                left + over
            } else {
                right - over
            }
        };
        end < span / 2.0
    };
    let interface = match banded {
        Some(banded) => banded.interface,
        None => {
            layer > 0
                && (change.old).is_some_and(|old| settings.interfaces.between(old, change.filament))
        }
    };
    let rows = banded.map_or(planned.wiping, |banded| f64::from(banded.rows));
    let staggered = match interface {
        true => 0.0,
        false => settings.stagger_in(layer, index, rows, beads.wipe),
    };
    let level = match (banded, first_row) {
        (Some(banded), Some(first_row)) if banded.split || ramless => first_row,
        (Some(banded), _) => f64::from(banded.at.ram) + f64::from(banded.ramming) + line / 2.0,
        _ => taken + planned.ramming + line / 2.0,
    };
    WayIn {
        from_left,
        gap: level + staggered,
        staggered,
        interface,
        run_in: (settings.interfaces.distance(change.filament)).filter(|_| interface),
    }
}

/// Where the wall and the brim of each layer are open for run-ins: on the
/// left or not, and how far back in the layer's frame with its `lift`. Each
/// goes through its own layer and those laid below it, which are turned end
/// for end every other one (`get_all_wall_skip_points`).
pub(crate) fn run_in_gaps(
    ways: &[Vec<WayIn>],
    laid: &[bool],
    depth: f64,
    lift: impl Fn(usize) -> f64,
) -> Vec<Vec<(bool, f64)>> {
    let mut gaps = vec![Vec::new(); ways.len()];
    for (layer, ways) in ways.iter().enumerate().filter(|(layer, _)| laid[*layer]) {
        for way in ways.iter().filter(|way| way.run_in.is_some()) {
            let y = way.gap + lift(layer);
            let below = (0..=layer).rev().filter(|below| laid[*below]);
            for lower in below.take(GAP_LAYERS) {
                gaps[lower].push(match (layer - lower).is_multiple_of(2) {
                    true => (way.from_left, y),
                    false => (!way.from_left, depth - y),
                });
            }
        }
    }
    gaps
}

/// What an interface adds to a change's purge.
pub(crate) struct Contact<'a> {
    pub interfaces: &'a Interfaces,
    pub filament: usize,
    pub way: WayIn,
    pub line: f64,
    pub span: f64,
    /// What a run-in lays, and how fast: the tower's own flow, at the speed
    /// a purge starts at.
    pub flow: Flow,
    pub speed: f64,
}

impl Contact<'_> {
    fn heat(&self) -> Option<f64> {
        let material = self.interfaces.materials.get(self.filament)?;
        material.temperature.filter(|_| self.interfaces.heat)
    }

    /// With the nozzle at the start of its first row (`interface_before_wipe`).
    pub(crate) fn before(&self, wipe: &mut Wipe, at: &dyn Fn(f64, f64) -> Point2) {
        if let Some(to) = self.heat() {
            wipe.strokes.push(TowerStroke::Heat(to));
            if self.interfaces.cooldown {
                wipe.strokes.push(TowerStroke::Usual(to, true));
            }
        }
        let prime = (self.interfaces.materials.get(self.filament))
            .filter(|_| self.interfaces.extra_prime)
            .map(|own| TowerStroke::Prime(own.prime + EXTRA_PRIME, PRIME_SPEED));
        let (side, outward) = match self.way.from_left {
            true => (0.0, -1.0),
            false => (self.span, 1.0),
        };
        let mm = |p: Point2| (unscaled(p.x), unscaled(p.y));
        let (cross, beyond) = (
            mm(at(side, self.way.gap)),
            mm(at(side + outward, self.way.gap)),
        );
        let step = (beyond.0 - cross.0, beyond.1 - cross.1);
        let out = (self.way.run_in)
            .map(|distance| self.interfaces.on_bed(cross, step, distance))
            .filter(|out| *out > 1e-4);
        let Some(out) = out else {
            wipe.strokes.extend(prime);
            return;
        };
        // Out through the gap and back in the same way, so that nothing is
        // dragged over the wall.
        let start = wipe.at();
        let inside = at(side - outward * self.line, self.way.gap);
        let strokes = [
            TowerStroke::Travel(inside),
            TowerStroke::Travel(at(side + outward * out, self.way.gap)),
        ];
        wipe.strokes.extend(strokes);
        wipe.strokes.extend(prime);
        for to in [inside, start] {
            if to != wipe.at() {
                (wipe.strokes).push(TowerStroke::RunIn(to, self.flow, self.speed));
            }
        }
    }

    /// The purge laid (`interface_after_wipe`).
    pub(crate) fn after(&self, wipe: &mut Wipe) {
        if let Some(to) = self.heat() {
            wipe.strokes.push(TowerStroke::Usual(to, false));
        }
    }
}

/// The box of `printable_area`, narrowed by each `extruder_printable_area`.
fn shared_bed(settings: &Settings) -> Result<Option<[f64; 4]>, ConfigError> {
    let area = |text: &str| {
        let points = (text.split([',', '#'])).filter_map(|point| {
            let (x, y) = point.trim().split_once('x')?;
            Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?))
        });
        points.fold(None, |around: Option<[f64; 4]>, (x, y)| {
            let [a, b, c, d] = around.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        })
    };
    let whole = settings.texts("printable_area").unwrap_or_default();
    let Some(mut shared) = area(&whole.join(",")) else {
        return Ok(None);
    };
    for own in settings
        .texts("extruder_printable_area")
        .unwrap_or_default()
    {
        if let Some(own) = area(own) {
            shared = [
                shared[0].max(own[0]),
                shared[1].max(own[1]),
                shared[2].min(own[2]),
                shared[3].min(own[3]),
            ];
        }
    }
    Ok(Some(shared).filter(|[a, b, c, d]| a < c && b < d))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(extra: &str) -> Interfaces {
        let json = format!(
            r##"{{"filament_type": ["PLA", "PETG", "PLA-CF", "PVA", "PLA"],
                "filament_is_support": ["0", "0", "0", "1", "1"],
                "filament_colour": ["#1", "#2", "#3", "#4", "#5"],
                "filament_tower_interface_print_temp": ["-1", "255", "-1", "0", "-1"],
                "nozzle_temperature_range_high": ["240", "260", "250", "230", "0"],
                "filament_tower_interface_pre_extrusion_dist": ["10", "4", "0", "8", "10"],
                "printable_area": ["0x0", "270x0", "270x270", "0x270"],
                "wipe_tower_interface_run_in": "1"{extra}}}"##
        );
        let settings = Settings::from_json(&json).unwrap();
        Interfaces::from_settings(&settings, true).unwrap()
    }

    #[test]
    fn a_change_is_an_interface_by_the_trigger_set() {
        let material = read("");
        assert!(material.between(0, 1) && material.between(0, 2) && material.between(0, 4));
        let family = read(r#", "wipe_tower_interface_trigger": "material_family_change""#);
        // PLA and PLA-CF are one family, a PLA support another.
        assert!(!family.between(0, 2) && family.between(0, 1) && family.between(0, 4));
        let every = read(r#", "wipe_tower_interface_trigger": "every_toolchange""#);
        assert!(every.between(0, 2) && every.between(0, 0));
        assert!(!Interfaces::default().between(0, 1));
    }

    #[test]
    fn a_filament_s_interface_temperature_is_its_highest_unless_set() {
        let temperatures: Vec<_> = (read("").materials.iter()).map(|m| m.temperature).collect();
        let expected = [Some(240.0), Some(255.0), Some(250.0), None, None];
        assert_eq!(temperatures, expected);
    }

    #[test]
    fn the_room_kept_is_the_longest_run_in_that_can_happen() {
        let interfaces = read("");
        // Into filament 1, 10 mm; between 2 and 3 only the 4 mm into 2.
        assert!((interfaces.reserve(&[0, 1], 0.5) - 10.25).abs() < 1e-9);
        assert!((interfaces.reserve(&[1, 2], 0.5) - 4.25).abs() < 1e-9);
        assert_eq!(interfaces.reserve(&[0], 0.5), 0.0);
    }

    #[test]
    fn a_run_in_stays_on_the_bed() {
        let interfaces = read("");
        assert_eq!(interfaces.on_bed((50.0, 50.0), (-1.0, 0.0), 10.0), 10.0);
        assert_eq!(interfaces.on_bed((6.0, 50.0), (-1.0, 0.0), 10.0), 6.0);
        assert_eq!(interfaces.on_bed((50.0, 268.0), (0.0, 1.0), 10.0), 2.0);
        assert_eq!(interfaces.on_bed((-1.0, 50.0), (-1.0, 0.0), 10.0), 0.0);
    }
}
