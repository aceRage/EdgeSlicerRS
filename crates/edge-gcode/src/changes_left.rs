//! How many filament changes a Bambu Lab printer still has ahead of it,
//! for its screen: `M73 E<n>` after each (GCodeProcessor.cpp
//! `record_filament_selection`, `remaining_filament_change_lines`).

/// The filament a line takes up, as the printer reads it: `T<n>`, which
/// `H<nozzle>` may follow, `M1020 S<n>`, and `;VT<n>`, which only says so.
/// From 255 on they are something else (`T1000`, `T65535`).
fn selected(line: &str) -> Option<u32> {
    let line = line.trim_start_matches([' ', '\t']);
    let number = (line.strip_prefix('T'))
        .or_else(|| line.strip_prefix(";VT"))
        .or_else(|| {
            let rest = line.strip_prefix("M1020")?;
            let rest = rest.split(';').next()?;
            rest.starts_with([' ', '\t'])
                .then(|| rest.split_once('S'))?
                .map(|(_, number)| number)
        })?
        .trim_start_matches([' ', '\t']);
    let end = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    number[..end]
        .parse()
        .ok()
        .filter(|filament| *filament < 255)
}

/// What to say of the changes left in `text`, the file between the
/// printer's own start and end G-code, and where: at the end of each line
/// that takes up another filament than the one before it did.
pub(crate) fn lines(text: &str) -> Vec<(usize, String)> {
    let mut last = None;
    let mut at = 0;
    let mut changes = Vec::new();
    for line in text.split_inclusive('\n') {
        at += line.len();
        if let Some(filament) = selected(line)
            && last.replace(filament).is_some_and(|last| last != filament)
        {
            changes.push(at);
        }
    }
    let count = changes.len();
    (changes.into_iter().enumerate())
        .map(|(index, at)| (at, format!("M73 E{}\n", count - 1 - index)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference's own case (test_gcode_timing.cpp, "The post-process
    /// writes M73 E after each filament change between start and end
    /// G-code").
    #[test]
    fn each_change_is_followed_by_those_left() {
        let text = ";VT0 H-1\nG1 X20 Y0 E1\nT0\nT1\nG1 X30 Y0 E1\nM1020 S0\n\
                    G1 X40 Y0 E1\nT1 H3\nG1 X50 Y0 E1\n";
        let said: Vec<(&str, String)> = (lines(text).into_iter())
            .map(|(at, line)| (text[..at].lines().last().unwrap(), line))
            .collect();
        assert_eq!(
            said,
            [
                ("T1", "M73 E2\n".to_owned()),
                ("M1020 S0", "M73 E1\n".to_owned()),
                ("T1 H3", "M73 E0\n".to_owned()),
            ]
        );
    }

    #[test]
    fn other_words_with_a_t_take_up_nothing() {
        assert_eq!(selected("  T3 H-1\n"), Some(3));
        assert_eq!(selected("M1020 S12 ; up\n"), Some(12));
        for line in [
            "T1000\n",
            "T65535\n",
            "T-1\n",
            "TIMELAPSE_TAKE_FRAME\n",
            "M1020 ; S1\n",
        ] {
            assert_eq!(selected(line), None, "{line}");
        }
        assert!(lines("G1 X1\nT2\nG1 X2\nT2\n").is_empty());
    }
}
