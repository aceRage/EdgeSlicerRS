//! The fans after a copy that a Bambu Lab printer may skip
//! (GCode/ObjectBlockFans.hpp; GCodeProcessor.cpp `run_post_process`).
//!
//! Such a printer skips a copy by dropping its blocks (`M624` to `M625`)
//! whole, the fan lines in them included. A fan line is written only where
//! the speed changes, so what follows a dropped block would print with the
//! fans as they were before it. A fan that a copy's block leaves at another
//! speed than it found it is therefore set once more before the next line
//! laid that is not the copy's: before the first block of another copy, or
//! before what is laid outside the blocks (the prime tower), unless a line
//! outside the blocks sets that fan first. With nothing skipped the line
//! sets the speed the fan already has.

use std::collections::{BTreeMap, BTreeSet};

/// Reads the finished file line by line.
#[derive(Debug, Default)]
pub(crate) struct BlockFans {
    /// Each fan's speed as last set: the words of its line but the fan's.
    fans: BTreeMap<String, String>,
    /// The same where the last block started.
    at_start: BTreeMap<String, String>,
    /// The fans to be set again.
    changed: BTreeSet<String>,
    /// The copy the last block is of.
    label: String,
    in_block: bool,
    /// Inside `M620 S<filament>` to `M621`, all of which the printer may
    /// pass over where it has that filament loaded.
    in_filament_change: bool,
    /// How deep in `M622 J<n>` to `M623`, which run only as the printer's
    /// own flags say (the timelapse among them).
    conditional: usize,
}

impl BlockFans {
    /// The lines to be written before `line`, as a rule none.
    pub(crate) fn before(&mut self, line: &[u8]) -> String {
        // Nothing but these is of interest, and most lines are neither.
        if !matches!(line.first(), Some(b'M' | b'G' | b' ' | b'\t')) {
            return String::new();
        }
        let code = line.split(|byte| *byte == b';').next().unwrap_or(line);
        let Ok(code) = std::str::from_utf8(code) else {
            return String::new();
        };
        let mut words = code.split_whitespace();
        match words.next() {
            Some("M624") => {
                let label = words.next().unwrap_or_default();
                // The copy's next block is dropped with it.
                let out = match label == self.label {
                    true => String::new(),
                    false => self.set_again(),
                };
                self.label = label.to_owned();
                self.in_block = true;
                self.conditional = 0;
                self.at_start.clone_from(&self.fans);
                return out;
            }
            Some("M625") => {
                if std::mem::take(&mut self.in_block) {
                    let changed = (self.fans.iter())
                        .filter(|(fan, speed)| self.at_start.get(*fan) != Some(speed))
                        .map(|(fan, _)| fan.clone());
                    self.changed.extend(changed);
                }
            }
            Some("M622") => self.conditional += 1,
            Some("M623") => self.conditional = self.conditional.saturating_sub(1),
            Some("M620") if words.next().is_some_and(|word| word.starts_with('S')) => {
                self.in_filament_change = true;
            }
            Some("M621") => self.in_filament_change = false,
            Some(command @ ("M106" | "M107")) if self.conditional == 0 => {
                // Without a `P` it is the part's fan, `P1`.
                let mut fan = "1";
                let mut speed: Vec<&str> = Vec::new();
                for word in words {
                    match word.strip_prefix('P') {
                        Some(named) => fan = named,
                        None => speed.push(word),
                    }
                }
                let speed = match command {
                    "M107" => "S0".to_owned(),
                    _ if speed.is_empty() => "S255".to_owned(),
                    _ => speed.join(" "),
                };
                if !self.in_block && !self.in_filament_change {
                    self.changed.remove(fan);
                }
                self.fans.insert(fan.to_owned(), speed);
            }
            Some("G1" | "G2" | "G3") if !self.in_block && !self.changed.is_empty() => {
                let (mut moves, mut feeds) = (false, false);
                for word in words {
                    match word.as_bytes()[0] {
                        b'X' | b'Y' => moves = true,
                        b'E' => feeds = word[1..].parse().is_ok_and(|e: f64| e > 0.0),
                        _ => {}
                    }
                }
                if moves && feeds {
                    return self.set_again();
                }
            }
            _ => {}
        }
        String::new()
    }

    fn set_again(&mut self) -> String {
        std::mem::take(&mut self.changed)
            .iter()
            .map(|fan| format!("M106 P{fan} {}\n", self.fans[fan]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference's own cases (test_tool_change_skip_block.cpp).
    #[test]
    fn only_a_fan_that_a_copy_s_blocks_change_is_set_again() {
        fn added(fans: &mut BlockFans, lines: &[&str]) -> String {
            lines
                .iter()
                .map(|line| fans.before(line.as_bytes()))
                .collect()
        }
        let (a, b, end) = ("M624 AQAAAAAAAAA=\n", "M624 AgAAAAAAAAA=\n", "M625\r\n");
        let lay = "G1 X1 Y1 E.5\n";
        let mut fans = BlockFans::default();
        let mut check = |lines: &[&str], expected: &str| {
            assert_eq!(added(&mut fans, lines), expected, "{lines:?}");
        };
        check(&["M106 S100\n", "M106 P2 S50 ; aux\n", lay], "");
        // Raised and set back, or written again at the same speed.
        let back = ["M106 S255\n", lay, "M106 P1 S100\n", "M106 P2 S50\n"];
        check(&[&[a], &back[..], &[end, b, end, lay]].concat(), "");
        // Changed: the last speed, of that fan alone, before the next copy
        // or a line laid outside the blocks, and not before a travel or a
        // retraction.
        let away = ["G1 X5 Y5 F60000\n", "G1 E-.8 F1800\n"];
        check(&[a, "M106 S255\n", "M106 S80\n", end, away[0], away[1]], "");
        check(&[b], "M106 P1 S80\n");
        check(&["M107\n", "M106 P3 S10\n", end], "");
        check(&[lay], "M106 P1 S0\nM106 P3 S10\n");
        check(&[lay, a, end, b, end], "");
        // The copy's next block is dropped with it. It undoes the change,
        // but may be the first one dropped.
        check(&[a, "M106 S70\n", end, a, "M106 S0\n", end], "");
        check(&[b, end], "M106 P1 S0\n");
        // Set outside the blocks before anything is laid: nothing to do.
        // Inside a change of filament that does not count.
        check(&[a, "M106 S70\n", end, "M106 S60\n", b, end], "");
        let change = ["M620 S1A\n", "M106 S0\n", "M621 S1A\n"];
        check(
            &[&[a, "M106 S70\n", end], &change[..], &[b, end]].concat(),
            "M106 P1 S0\n",
        );
        // Lines only some printers run, and comments.
        let maybe = ["M622 J1\n", "M106 S1\n", "M623\n", "; M106 S2\n"];
        check(&[&[a], &maybe[..], &[end, b, end]].concat(), "");
    }
}
