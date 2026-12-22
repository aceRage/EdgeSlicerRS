//! Absolute extrusion (`use_relative_e_distances` off, `M82`).
//!
//! The writer, and every pass that reads a layer's text again, work in
//! relative extrusion: a line's E is what it feeds. Where the profile
//! asks for absolute extrusion the finished text is turned into it here,
//! last of all, a part of the file at a time, before the file is timed.
//! The reference counts it as it writes (Extruder.cpp `extrude`,
//! `retract`); its passes then each have to undo that, and some do less
//! for it (SpiralVase.cpp leaves the first and last layer's tapering out).
//!
//! The count starts again (`G92 E0`) where the reference starts it again
//! (GCodeWriter.cpp `reset_e`): after a retraction (GCode.cpp `retract`),
//! after a tool is taken up (`toolchange`), and after each copy that can
//! be skipped (`add_object_end_labels`).
//!
//! The printer's own G-code is left as it is written, and followed, so
//! that what comes after it goes on from where it left the extruder: in
//! `M83` it is put back to `M82`, and after a macro, which may have moved
//! the extruder, the count starts again. The reference does neither: a
//! template that leaves `M83` in force has every line after it extrude
//! its whole count so far.

/// Around the lines of a template in the text the writer hands on, in
/// absolute extrusion alone; taken out here.
pub(crate) const TEMPLATE_START: &[u8] = b";_TEMPLATE_START\n";
pub(crate) const TEMPLATE_END: &[u8] = b";_TEMPLATE_END\n";

/// E is written to five decimals: whole numbers of that keep the count
/// exact however long the print.
const PLACES: f64 = 1e5;

/// Where the extruder stands as the printer counts it.
#[derive(Debug)]
pub(crate) struct Absolute {
    /// In hundred-thousandths of a millimetre.
    e: i64,
    /// Whether `M82` is in force.
    absolute: bool,
    /// Whether the count starts again before the next line that feeds.
    reset: bool,
    /// Inside a template.
    template: bool,
}

impl Absolute {
    /// Before the first line: nothing is known of the printer.
    pub(crate) fn new() -> Self {
        Self {
            e: 0,
            absolute: false,
            reset: true,
            template: false,
        }
    }

    /// `text`, whose E are relative outside templates, in absolute E.
    pub(crate) fn convert(&mut self, text: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() + text.len() / 16);
        for line in text.split_inclusive(|byte| *byte == b'\n') {
            if line == TEMPLATE_START {
                self.template = true;
            } else if line == TEMPLATE_END {
                self.template = false;
            } else {
                self.line(line, &mut out);
            }
        }
        out
    }

    fn line(&mut self, line: &[u8], out: &mut Vec<u8>) {
        let code = line.split(|byte| *byte == b';').next().unwrap_or(line);
        let mut words = code
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|word| !word.is_empty());
        let command = words.next().unwrap_or_default();
        let bare = words.clone().next().is_none();
        let upper = command.to_ascii_uppercase();
        let feeds = matches!(upper.as_slice(), b"G0" | b"G1" | b"G2" | b"G3");
        let word = |letter: u8| {
            words
                .clone()
                .find(|word| word[0].eq_ignore_ascii_case(&letter))
        };
        let e = word(b'E').and_then(|word| {
            let value: f64 = std::str::from_utf8(&word[1..]).ok()?.parse().ok()?;
            Some((value * PLACES).round() as i64)
        });
        if feeds && !self.template {
            let (Some(fed), Some(word)) = (e, word(b'E')) else {
                out.extend_from_slice(line);
                return;
            };
            if !self.absolute {
                out.extend_from_slice(b"M82\n");
                self.absolute = true;
            }
            if self.reset {
                self.start_again(out);
            }
            self.e += fed;
            // The word is a piece of the line: where it lies in it.
            let at = word.as_ptr() as usize - line.as_ptr() as usize;
            out.extend_from_slice(&line[..at]);
            let sign = if self.e < 0 { "-" } else { "" };
            let count = self.e.unsigned_abs();
            out.extend_from_slice(
                format!("E{sign}{}.{:05}", count / 100_000, count % 100_000).as_bytes(),
            );
            out.extend_from_slice(&line[at + word.len()..]);
            // Pulled back with nothing else: a retraction's end.
            if fed < 0 && [b'X', b'Y', b'Z'].iter().all(|axis| !has(code, *axis)) {
                self.start_again(out);
            }
            return;
        }
        out.extend_from_slice(line);
        match upper.as_slice() {
            b"G0" | b"G1" | b"G2" | b"G3" => {
                if let Some(e) = e {
                    self.e = if self.absolute { e } else { self.e + e };
                }
            }
            b"M82" => self.absolute = true,
            b"M83" => self.absolute = false,
            b"G92" => {
                if let Some(e) = e {
                    (self.e, self.reset) = (e, false);
                } else if bare {
                    (self.e, self.reset) = (0, false);
                }
            }
            b"M625" | b"EXCLUDE_OBJECT_END" => self.start_again(out),
            b"M486" if word(b'S') == Some(b"S-1") => self.start_again(out),
            [b'T', digits @ ..] if !digits.is_empty() && digits.iter().all(u8::is_ascii_digit) => {
                self.reset = true;
            }
            [] => {}
            // A macro of the printer's: what it does is not known here.
            [first, rest @ ..] if self.template => {
                let plain = first.is_ascii_uppercase()
                    && !rest.is_empty()
                    && rest
                        .iter()
                        .all(|byte| byte.is_ascii_digit() || *byte == b'.');
                self.reset |= !plain;
            }
            _ => {}
        }
    }

    /// `G92 E0`, unless the count is at nothing already.
    fn start_again(&mut self, out: &mut Vec<u8>) {
        if self.reset || self.e != 0 {
            out.extend_from_slice(b"G92 E0\n");
        }
        (self.e, self.reset) = (0, false);
    }
}

/// Whether a line of G-code has a word for `axis`.
fn has(code: &[u8], axis: u8) -> bool {
    code.split(|byte| byte.is_ascii_whitespace())
        .skip(1)
        .any(|word| word.first() == Some(&axis))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn converted(text: &str) -> String {
        let mut absolute = Absolute::new();
        // In two parts, as a file is: the count goes on over them.
        let at = text.len() / 2 + text[text.len() / 2..].find('\n').unwrap() + 1;
        let mut out = absolute.convert(&text.as_bytes()[..at]);
        out.extend(absolute.convert(&text.as_bytes()[at..]));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn e_is_counted_up_and_starts_again_after_a_retraction_and_a_tool() {
        let text = "M82 ; use absolute distances for extrusion\nG92 E0\n\
                    G1 X10 Y0 E0.50000 F1800\nG1 X20 E0.25001 ; E9 said\nG1 X30 F9000\n\
                    G3 X40 Y1 I1 J2 E0.10000\n\
                    G1 X39 E-0.30000\nG1 E-0.50000 F2400\nG1 X0 Y0\nG1 E0.80000\n\
                    G1 X5 E0.20000\nEXCLUDE_OBJECT_END NAME=a\nT1\nG1 X6 E1.00000\n";
        assert_eq!(
            converted(text),
            "M82 ; use absolute distances for extrusion\nG92 E0\n\
             G1 X10 Y0 E0.50000 F1800\nG1 X20 E0.75001 ; E9 said\nG1 X30 F9000\n\
             G3 X40 Y1 I1 J2 E0.85001\n\
             G1 X39 E0.55001\nG1 E0.05001 F2400\nG92 E0\nG1 X0 Y0\nG1 E0.80000\n\
             G1 X5 E1.00000\nEXCLUDE_OBJECT_END NAME=a\nG92 E0\nT1\nG92 E0\nG1 X6 E1.00000\n"
        );
    }

    #[test]
    fn a_template_is_left_alone_and_gone_on_from() {
        let text = "M82\nG92 E0\nG1 X1 E1.00000\n;_TEMPLATE_START\nG1 E3 F300\nG1 X2 E3.5\n\
                    ;_TEMPLATE_END\nG1 X3 E0.50000\n;_TEMPLATE_START\nM83\nG1 E-2\nG1 E2\n\
                    ;_TEMPLATE_END\nG1 X4 E0.50000\n;_TEMPLATE_START\nTIMELAPSE_TAKE_FRAME\n\
                    ;_TEMPLATE_END\nG1 X5 E0.50000\n";
        assert_eq!(
            converted(text),
            "M82\nG92 E0\nG1 X1 E1.00000\nG1 E3 F300\nG1 X2 E3.5\nG1 X3 E4.00000\n\
             M83\nG1 E-2\nG1 E2\nM82\nG1 X4 E4.50000\nTIMELAPSE_TAKE_FRAME\nG92 E0\n\
             G1 X5 E0.50000\n"
        );
    }
}
