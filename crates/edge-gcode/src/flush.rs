//! What a printer's own G-code flushes of each filament, as the
//! reference's G-code processor reads it from the file it has just
//! written and counts it into the filament each print uses
//! (GCodeProcessor.cpp `update_flush_per_filament`): on an Elegoo
//! printer each `M6211` purge (ElegooGCodeProcessorHelper.cpp
//! `process_elegoo_M6211`), and on a printer whose change G-code marks
//! its purge between `; FLUSH_START` and `; FLUSH_END` (Bambu Lab's)
//! what is pushed out there with the head standing still
//! (GCodeProcessor.cpp `process_G1`, `m_flushing`). The newer ones (H2D,
//! H2C, H2S, X2D, P2S, A2L) flush in their firmware, and their change
//! G-code tells what: `;VG1 E<mm>` between `; VFLUSH_START` and
//! `; VFLUSH_END` (`process_virtual_flush_move`).
//!
//! A purge first pushes out what the filament put away left in the nozzle
//! (`nozzle_volume`), which is that one's, and then the new filament
//! (`book_flush_volume`). The reference takes the filament printed last
//! for the one put away. On a printer of several nozzles that one is
//! still in its own, and what is pushed out is what the new filament's
//! nozzle held; that is what is counted here, not as there.
//!
//! What the templates draw while they move, a start G-code's purge line,
//! is counted too, as there (`EMoveType::Extrude`): on the filament in
//! use. A push with the head standing still outside the marks is not: it
//! takes filament up to the nozzle that was pulled back before.
//!
//! An `M6211` shorter than what the nozzle holds is all the filament's
//! put away here; `process_elegoo_M6211` books it to the new one, against
//! its own comment and `book_flush_volume`.

use std::f64::consts::PI;

use crate::settings::PrintSettings;

#[derive(Clone, Debug, Default)]
pub(crate) struct Flushed {
    /// mm³ flushed or drawn by templates of each filament.
    volumes: Vec<f64>,
    /// mm³ of that pushed out by a purge, not drawn.
    pushed: Vec<f64>,
    /// The filament in use, as the file has selected it.
    current: usize,
    /// The filament each nozzle holds, by [`nozzle`].
    holds: Vec<Option<usize>>,
    /// What the filament put away left in the nozzle in use, in mm³, and
    /// has not been pushed out yet.
    left: Option<(usize, f32)>,
    /// Between `; FLUSH_START` and `; FLUSH_END`.
    flushing: bool,
    /// Between `; VFLUSH_START` and `; VFLUSH_END`.
    by_firmware: bool,
    /// Whether a template has been read: the first starts from the zero
    /// of every axis, in absolute distances (`GCodeProcessor::reset`).
    begun: bool,
}

/// Which nozzle `filament` prints from, by a number of its own.
fn nozzle(all: &[PrintSettings], filament: usize) -> usize {
    let s = &all[filament];
    if let Some(map) = &s.plate.nozzles {
        map.nozzle(filament)
    } else if s.tools == 1 || s.single_nozzle {
        0
    } else {
        filament
    }
}

/// Where the templates' moves have left the head and the filament, as far
/// as they say.
struct At {
    /// X, Y and E.
    place: [Option<f32>; 3],
    /// G91.
    relative: bool,
    /// M83.
    feeds_relative: bool,
}

impl At {
    /// Takes up a word's `value` on `axis`: how far that moves it, None
    /// where it is not known.
    fn go(&mut self, axis: usize, value: f32) -> Option<f32> {
        if self.relative || (axis == 2 && self.feeds_relative) {
            if let Some(at) = &mut self.place[axis] {
                *at += value;
            }
            return Some(value);
        }
        let from = self.place[axis].replace(value);
        from.map(|from| value - from)
    }
}

impl Flushed {
    /// For a print that starts with filament `first`, which the start
    /// G-code brings into its nozzle.
    pub(crate) fn new(all: &[PrintSettings], first: usize) -> Self {
        let mut new = Self {
            volumes: vec![0.0; all.len()],
            pushed: vec![0.0; all.len()],
            current: first,
            ..Self::default()
        };
        if first < all.len() {
            new.hold(all, first);
        }
        new
    }

    /// mm³ flushed or drawn by templates of `filament`.
    pub(crate) fn volume(&self, filament: usize) -> f64 {
        self.volumes.get(filament).copied().unwrap_or(0.0)
    }

    /// mm³ of that pushed out by a purge.
    pub(crate) fn pushed(&self, filament: usize) -> f64 {
        self.pushed.get(filament).copied().unwrap_or(0.0)
    }

    /// `volume` mm³ of `filament` pushed out.
    fn push(&mut self, filament: usize, volume: f32) {
        self.add(filament, volume);
        if let Some(sum) = self.pushed.get_mut(filament) {
            *sum += f64::from(volume);
        }
    }

    fn add(&mut self, filament: usize, volume: f32) {
        if let Some(sum) = self.volumes.get_mut(filament) {
            *sum += f64::from(volume);
        }
    }

    /// Puts `filament` into its nozzle and says what that held.
    fn hold(&mut self, all: &[PrintSettings], filament: usize) -> Option<usize> {
        let nozzle = nozzle(all, filament);
        if self.holds.len() <= nozzle {
            self.holds.resize(nozzle + 1, None);
        }
        self.holds[nozzle].replace(filament)
    }

    /// `volume` mm³ pushed out: what is left of the filament put away
    /// first, then the one in use (`book_flush_volume`).
    fn flush(&mut self, volume: f32) {
        let mut volume = volume;
        if let Some((old, left)) = &mut self.left {
            let (old, out) = (*old, left.min(volume));
            *left -= out;
            volume -= out;
            if *left <= 0.0 {
                self.left = None;
            }
            self.push(old, out);
        }
        self.push(self.current, volume);
    }

    /// The file selects `filament` (a `T` line, `process_T`).
    pub(crate) fn select(&mut self, filament: usize, all: &[PrintSettings]) {
        if filament < all.len() && filament != self.current {
            self.current = filament;
            self.left = (self.hold(all, filament))
                .filter(|held| *held != filament)
                .map(|held| (held, all[0].nozzle_volume as f32));
        }
    }

    /// Reads a stretch of G-code the printer's templates wrote.
    pub(crate) fn read(&mut self, text: &str, all: &[PrintSettings]) {
        if all.is_empty() {
            return;
        }
        let elegoo = all[0].elegoo;
        let mut at = match std::mem::replace(&mut self.begun, true) {
            false => At {
                place: [Some(0.0); 3],
                relative: false,
                feeds_relative: false,
            },
            // The print's own moves since the last one are not followed.
            true => At {
                place: [None; 3],
                relative: false,
                feeds_relative: !all[0].absolute_e,
            },
        };
        for line in text.lines() {
            let (code, comment) = match line.split_once(';') {
                Some((code, comment)) => (code.trim(), Some(comment)),
                None => (line.trim(), None),
            };
            if let Some(comment) = comment {
                if comment.starts_with(" FLUSH_START") {
                    self.flushing = true;
                } else if comment.starts_with(" FLUSH_END") {
                    self.flushing = false;
                } else if comment.starts_with(" VFLUSH_START") {
                    self.by_firmware = true;
                } else if comment.starts_with(" VFLUSH_END") {
                    self.by_firmware = false;
                } else if self.by_firmware
                    && code.is_empty()
                    && let Some(push) = comment.strip_prefix("VG1 ")
                    && let Some(e) = push
                        .split_whitespace()
                        .find_map(|word| word.strip_prefix('E')?.parse::<f32>().ok())
                    && e > 0.0
                {
                    self.flush(area(&all[self.current]) * e);
                }
            }
            let Some(command) = code.split_whitespace().next() else {
                continue;
            };
            let value = |letter: char| {
                code.split_whitespace()
                    .skip(1)
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f32>().ok())
            };
            if let Some(number) = command.strip_prefix('T') {
                // Bambu Lab's own T numbers above 254 are not changes.
                if let Ok(filament) = number.parse::<usize>()
                    && filament <= 254
                {
                    self.select(filament, all);
                }
                continue;
            }
            match command {
                // `M6211 T<filament> L<length>`: change to the filament
                // and purge that length of it.
                "M6211" if elegoo => {
                    if let (Some(length), Some(filament)) = (value('L'), value('T'))
                        && length > 0.0
                        && filament >= 0.0
                        && (filament.round() as usize) < all.len()
                    {
                        let filament = filament.round() as usize;
                        self.select(filament, all);
                        self.flush(area(&all[filament]) * length);
                    }
                }
                "G90" => at.relative = false,
                "G91" => at.relative = true,
                "M82" => at.feeds_relative = false,
                "M83" => at.feeds_relative = true,
                "G92" => {
                    for (axis, letter) in ['X', 'Y', 'E'].into_iter().enumerate() {
                        if let Some(value) = value(letter) {
                            at.place[axis] = Some(value);
                        }
                    }
                }
                "G0" | "G1" | "G2" | "G3" => {
                    // To a place from one that is not known is a move.
                    let mut moved = ['X', 'Y'].map(|_| false);
                    for (axis, letter) in ['X', 'Y'].into_iter().enumerate() {
                        moved[axis] = value(letter)
                            .is_some_and(|value| at.go(axis, value).is_none_or(|by| by != 0.0));
                    }
                    let fed = value('E').and_then(|e| at.go(2, e)).unwrap_or(0.0);
                    if fed <= 0.0 {
                        continue;
                    }
                    let volume = area(&all[self.current]) * fed;
                    let arc = matches!(command, "G2" | "G3");
                    if arc || moved[0] || moved[1] {
                        self.add(self.current, volume);
                    } else if self.flushing && value('Z').is_none() {
                        // A push of filament with the head standing still
                        // (`EMoveType::Unretract`).
                        self.flush(volume);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The filament's cross-section, in single precision as there.
fn area(settings: &PrintSettings) -> f32 {
    let radius = 0.5 * settings.filament_diameter as f32;
    PI as f32 * radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(elegoo: bool) -> Vec<PrintSettings> {
        let one = PrintSettings {
            elegoo,
            tools: 1,
            nozzle_volume: 100.0,
            ..PrintSettings::default()
        };
        vec![one.clone(), one]
    }

    /// Two nozzles, a filament's by `extruders`, from 1.
    fn on_nozzles(extruders: &[u32]) -> Vec<PrintSettings> {
        let mut one = PrintSettings {
            tools: 2,
            single_nozzle: false,
            nozzle_volume: 100.0,
            ..PrintSettings::default()
        };
        one.plate.nozzles = Some(crate::settings::NozzleMap {
            extruders: extruders.to_vec(),
            ..Default::default()
        });
        vec![one; extruders.len()]
    }

    #[test]
    fn an_elegoo_purge_is_first_what_the_nozzle_holds() {
        let all = tools(true);
        let mut flushed = Flushed::new(&all, 0);
        let area = f64::from(area(&all[0]));
        // The start G-code loads filament 1 and purges 200 mm of it.
        flushed.read("M6211 A1 L200 T0 Q210 R210 S210\nM6211 T0 L0 M523", &all);
        assert!((flushed.volume(0) - 200.0 * area).abs() < 1e-2);
        // All of it pushed out, none of it drawn; a line drawn is not.
        assert_eq!(flushed.pushed(0), flushed.volume(0));
        let mut drawn = Flushed::new(&all, 0);
        drawn.read("M83\nG1 X10 Y0 E2", &all);
        assert!((drawn.volume(0) - 2.0 * area).abs() < 1e-2);
        assert_eq!(drawn.pushed(0), 0.0);
        // Each change purges the 100 mm³ the other left, then its own.
        flushed.read("M6211 T1 L52.1353 M523 N523 Q210 R240 S210\nT1", &all);
        assert!((flushed.volume(0) - 200.0 * area - 100.0).abs() < 1e-2);
        assert!((flushed.volume(1) - 52.1353 * area + 100.0).abs() < 1e-2);
        // A purge shorter than that is all the other's.
        let before = flushed.volume(0);
        flushed.read("M6211 T0 L28.4374 M523\nT0", &all);
        assert!((flushed.volume(1) - (52.1353 + 28.4374) * area + 100.0).abs() < 1e-2);
        assert_eq!(flushed.volume(0), before);
        // Not on another make of printer.
        let mut other = Flushed::new(&tools(false), 0);
        other.read("M6211 T1 L52 M523", &tools(false));
        assert_eq!(other.volume(1), 0.0);
    }

    #[test]
    fn a_flush_of_the_firmware_s_is_told_by_its_marks() {
        let all = tools(false);
        let mut flushed = Flushed::new(&all, 0);
        let area = f64::from(area(&all[0]));
        flushed.read(
            "T1 H0\n;VG1 E4 F311\n; VFLUSH_START\n;VG1 E41.5 F498\n;VG1 E68.9 F623\n\
             ;VG1 E0 F623\nSYNC T15\n; VFLUSH_END\n;VG1 E9 F300",
            &all,
        );
        // The pushes outside the marks take filament back up to the nozzle.
        assert!((flushed.volume(0) - 100.0).abs() < 1e-2);
        assert!((flushed.volume(1) - 110.4 * area + 100.0).abs() < 1e-2);
    }

    #[test]
    fn a_nozzle_flushes_the_filament_it_held_itself() {
        // Filaments 1 and 3 on the one nozzle, 2 on the other.
        let all = on_nozzles(&[1, 2, 1]);
        let area = f64::from(area(&all[0]));
        let mut flushed = Flushed::new(&all, 0);
        let push = |tool: usize| format!("T{tool}\n; VFLUSH_START\n;VG1 E60 F600\n; VFLUSH_END");
        // Nothing of this print was in the second nozzle.
        flushed.read(&push(1), &all);
        assert_eq!(flushed.volume(0), 0.0);
        assert!((flushed.volume(1) - 60.0 * area).abs() < 1e-2);
        // Filament 3 pushes out filament 1, not the one printed last.
        flushed.read(&push(2), &all);
        assert!((flushed.volume(0) - 100.0).abs() < 1e-2);
        assert!((flushed.volume(1) - 60.0 * area).abs() < 1e-2);
        assert!((flushed.volume(2) - 60.0 * area + 100.0).abs() < 1e-2);
        // Back to one that is still in its nozzle.
        flushed.read(&push(1), &all);
        assert!((flushed.volume(1) - 120.0 * area).abs() < 1e-2);
    }

    #[test]
    fn a_marked_flush_is_what_is_pushed_out_standing_still() {
        let all = tools(false);
        let mut flushed = Flushed::new(&all, 0);
        let area = f64::from(area(&all[0]));
        flushed.read(
            "M83\nT1\n; FLUSH_START\nG1 E23.7\nG1 X10 E5\nG1 E-2 F1800\nG1 E30 F523\n; FLUSH_END\nG1 E50",
            &all,
        );
        // 53.7 mm standing still, and 5 drawn; nothing pushed outside the
        // marks.
        assert!((flushed.volume(0) - 100.0).abs() < 1e-2);
        assert!((flushed.volume(1) - 58.7 * area + 100.0).abs() < 1e-2);
    }

    #[test]
    fn a_purge_line_is_counted_in_either_kind_of_distance() {
        let all = tools(false);
        let area = f64::from(area(&all[0]));
        let drawn = |text: &str| {
            let mut flushed = Flushed::new(&all, 1);
            flushed.read(text, &all);
            assert_eq!(flushed.volume(0), 0.0);
            flushed.volume(1) / area
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        // The H2D's: up to the nozzle, then a line along x.
        let line = "M83\nG1 E45 F600\nG1 E-3 F1800\nG1 X250\nG1 E5\nG1 X290 E10 F600";
        assert!(near(drawn(line), 10.0));
        // The same said in absolute distances, 45 - 3 + 5 + 10.
        let line = "M82\nG1 E45\nG1 E42\nG1 X250\nG1 E47\nG1 X290 E57\nG92 E0\nG1 Y9 E2";
        assert!(near(drawn(line), 12.0));
        // To where the head already is, it is only a push; G91 counts E too.
        let line = "M83\nG1 X20\nG1 X20 E7\nG91\nM82\nG1 X0 E7\nG1 X1 E2\nG3 I5 E1";
        assert!(near(drawn(line), 3.0));
    }
}
