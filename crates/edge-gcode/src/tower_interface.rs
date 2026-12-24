//! A purge onto another kind of material on the prime tower, as the writer
//! gives it: the nozzle hotter for it, and more filament pushed out before
//! it (WipeTower2.cpp `interface_before_wipe`, `interface_after_wipe`).

use std::io::{self, Write};

use edge_extrusion::TowerStroke;

use crate::{TowerWipe, Writer};

impl TowerWipe<'_> {
    /// The temperature it is purged at as a tower interface; none for any
    /// other change, or where that has none of its own.
    pub(crate) fn interface(&self) -> Option<f64> {
        self.strokes.iter().find_map(|stroke| match stroke {
            TowerStroke::Heat(to) => Some(*to),
            _ => None,
        })
    }
}

impl Writer<'_> {
    /// The temperature the tool in use prints at.
    pub(crate) fn usual(&self) -> f64 {
        self.temperature(self.state.tool, self.state.first_layer)
    }

    /// The nozzle in use, which is not named, taken to a temperature.
    fn heat_in_use(&mut self, temperature: f64, wait: bool, why: &str) -> io::Result<()> {
        let word = match (self.settings.reprap, wait) {
            (true, _) => "G10",
            (false, true) => "M109",
            (false, false) => "M104",
        };
        writeln!(self.out, "{word} S{temperature:.0} ; {why}")?;
        if self.settings.reprap && wait {
            writeln!(self.out, "M116 ; wait for temperature to be reached")?;
        }
        Ok(())
    }

    /// Waits for the temperature of a tower interface, unless it was
    /// `waited` for beside the tower.
    pub(crate) fn tower_interface(&mut self, to: f64, waited: bool) -> io::Result<()> {
        writeln!(self.out, "; tower interface")?;
        if waited || to == self.usual() {
            return Ok(());
        }
        self.heat_in_use(to, true, "tower interface temperature")
    }

    /// The usual temperature again after an interface at `from`. Before the
    /// purge (`soon`) it is not waited for. After it, it is where the nozzle
    /// has to heat up, so that the part is not begun too cold: also where it
    /// was asked for before the purge, which the reference trusts to have
    /// been long enough.
    pub(crate) fn after_tower_interface(&mut self, from: f64, soon: bool) -> io::Result<()> {
        let usual = self.usual();
        if usual == from {
            return Ok(());
        }
        let why = match soon {
            true => "tower interface cool down during tower",
            false => "tower interface done, normal temperature",
        };
        self.heat_in_use(usual, !soon && usual > from, why)
    }

    /// `length` mm of filament pushed out standing still: used, though it is
    /// no line.
    pub(crate) fn tower_prime(&mut self, length: f64, speed: f64) -> io::Result<()> {
        self.prime()?;
        self.feed(speed);
        let feed_word = self.feed_word();
        writeln!(self.out, "G1 E{length:.5}{feed_word}")?;
        let volume = length * self.filament_area;
        self.state.summary.filament_mm += length;
        self.state.summary.filament_mm3 += volume;
        if let Some(used) = self.state.used.get_mut(self.state.tool) {
            used.0 += length;
            used.1 += volume;
        }
        self.spend(length / speed);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use edge_extrusion::Flow;
    use edge_geom::Point2;

    use super::*;
    use crate::{
        Layer, PrintSettings, Summary,
        tests::{one_layer, wall},
        write_tools,
    };

    /// The commands of a block on the tower by a filament that prints at
    /// 240 °C, purged at `heat` as an interface, `soon` with the usual
    /// temperature asked for before the purge; and what was used.
    fn block(heat: f64, soon: bool, more: &dyn Fn(&mut PrintSettings)) -> (Vec<String>, Summary) {
        pushed(3.0, heat, soon, more)
    }

    /// The same with `prime` mm pushed out standing still.
    fn pushed(
        prime: f64,
        heat: f64,
        soon: bool,
        more: &dyn Fn(&mut PrintSettings),
    ) -> (Vec<String>, Summary) {
        let at = |x: f64| Point2::from_mm(x, 45.0);
        let flow = Flow::new(0.5, 0.2, 0.4).unwrap();
        let mut strokes = vec![TowerStroke::Heat(heat)];
        strokes.extend(soon.then_some(TowerStroke::Usual(heat, true)));
        strokes.extend([
            TowerStroke::Travel(at(30.0)),
            TowerStroke::Prime(prime, 1.5),
            TowerStroke::RunIn(at(41.0), flow, 20.0),
            TowerStroke::Lay(at(59.0), 29.7),
            TowerStroke::Usual(heat, false),
        ]);
        let part = [wall(100.0, 100.0, 10.0, 0)];
        let layer = |z: f64, filament: usize, wipe| Layer {
            z,
            filament,
            wipe,
            ..one_layer(&part, &[0..1], &[])[0]
        };
        let wipe = TowerWipe {
            start: at(41.0),
            load: &[],
            strokes: &strokes,
            flow,
            wipe_path: &[],
            sides: Some([40.0, 60.0]),
            cool: None,
        };
        let plan = [
            layer(0.2, 0, None),
            layer(0.4, 0, None),
            layer(0.4, 1, Some(wipe)),
        ];
        let settings = [0, 1].map(|_| {
            let mut own = PrintSettings {
                nozzle_temperature: 240.0,
                nozzle_temperature_initial_layer: 235.0,
                ..PrintSettings::default()
            };
            more(&mut own);
            own
        });
        let mut out = Vec::new();
        let summary = write_tools(&mut out, &plan, &settings).unwrap();
        let text = String::from_utf8(out).unwrap();
        let from = text.find("; tower interface\n").unwrap();
        let from = text[..from].rfind("_WAIT_FOR_TEMP").map_or(from, |wait| {
            text[..wait].rfind('\n').map_or(0, |line| line + 1)
        });
        let lines = text[from..].lines().map(str::to_owned).collect();
        (lines, summary)
    }

    fn heats(lines: &[String]) -> Vec<&str> {
        (lines.iter())
            .filter(|line| **line != "M104 S0")
            .filter(|line| {
                ["M104", "M109", "G10", "M116"]
                    .iter()
                    .any(|word| line.starts_with(word))
            })
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn an_interface_is_waited_for_and_left_again() {
        let (lines, _) = block(260.0, false, &|_| {});
        let place = |start: &str| {
            (lines.iter().position(|line| line.starts_with(start)))
                .unwrap_or_else(|| panic!("no {start}: {lines:#?}"))
        };
        let order = [
            "M109 S260 ; tower interface temperature",
            "G1 X30.000",
            "G1 E3.00000 F90",
            "G1 X41.000 Y45.000 E",
            "G1 X59.000 Y45.000 E",
            "M104 S240 ; tower interface done, normal temperature",
        ]
        .map(place);
        assert!(order.is_sorted(), "{lines:#?}");
        // A purge colder than the part waits for the part's own heat.
        let (lines, _) = block(225.0, false, &|_| {});
        assert_eq!(
            heats(&lines),
            [
                "M109 S225 ; tower interface temperature",
                "M109 S240 ; tower interface done, normal temperature"
            ]
        );
        // One the filament prints at anyway asks for nothing.
        let (lines, _) = block(240.0, false, &|_| {});
        assert!(heats(&lines).is_empty(), "{lines:#?}");
    }

    #[test]
    fn it_cools_during_the_purge_where_asked_for() {
        let (lines, _) = block(260.0, true, &|_| {});
        let cool = "M104 S240 ; tower interface cool down during tower";
        let expected = ["M109 S260 ; tower interface temperature", cool];
        assert_eq!(heats(&lines), expected);
        // Heating up is waited for before the part all the same.
        let (lines, _) = block(225.0, true, &|_| {});
        assert_eq!(
            heats(&lines)[1..],
            [cool, "M109 S240 ; tower interface done, normal temperature"]
        );
    }

    #[test]
    fn the_wait_beside_the_tower_is_for_the_interface() {
        let (lines, _) = block(260.0, false, &|own| own.wait_at_tower = true);
        assert_eq!(
            heats(&lines),
            [
                "M109 S260 ; _WAIT_FOR_TEMP_ON_WIPE_TOWER",
                "M104 S240 ; tower interface done, normal temperature"
            ]
        );
        let (lines, _) = block(260.0, false, &|own| own.reprap = true);
        assert_eq!(
            heats(&lines)[1],
            "M116 ; wait for temperature to be reached"
        );
    }

    #[test]
    fn what_is_pushed_out_standing_is_used() {
        let used = |prime: f64| pushed(prime, 260.0, false, &|_| {}).1.filament_mm3;
        let area = std::f64::consts::PI * 1.75 * 1.75 / 4.0;
        assert!((used(5.0) - used(3.0) - 2.0 * area).abs() < 1e-6);
    }
}
