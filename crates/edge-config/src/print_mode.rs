//! The print modes of a printer with two print heads on one gantry (Sovol
//! M1D): "Multi", every filament with tool changes; "Single", one tool for
//! everything; and "Copy" and "Mirror", where the left head prints and the
//! firmware has the right one lay the same beside it, mirrored for "Mirror".
//! Only a printer with `print_mode_support` has them.
//!
//! Ported from PrintMode.cpp.

use crate::{ConfigError, Settings};

/// A mode other than "Multi".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintModeKind {
    Single,
    Copy,
    Mirror,
}

/// The mode a print is made in, where it is not "Multi".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintMode {
    pub kind: PrintModeKind,
    /// From 0: the tool "Single" prints with, or the slot of the right head
    /// that is heated for the copy, 1 and up.
    pub tool: usize,
    /// The filament everything is printed in, from 0.
    pub filament: usize,
}

impl PrintMode {
    /// The mode in force (`resolve_print_mode`): none is "Multi", which is
    /// every printer without `print_mode_support`, and one of a single
    /// nozzle asked for a copy.
    pub fn of(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        if settings.flag("print_mode_support")? != Some(true) {
            return Ok(None);
        }
        let kind = match settings.text("print_mode").map(str::trim) {
            None | Some("multi" | "0") => return Ok(None),
            Some("single" | "1") => PrintModeKind::Single,
            Some("copy" | "2") => PrintModeKind::Copy,
            Some("mirror" | "3") => PrintModeKind::Mirror,
            Some(other) => {
                return Err(ConfigError::BadValue {
                    key: "print_mode".into(),
                    found: other.into(),
                    expected: "multi, single, copy or mirror",
                });
            }
        };
        let last = (settings.texts("nozzle_diameter"))
            .map_or(1, <[String]>::len)
            .max(1)
            - 1;
        let tool = settings.integer("print_mode_tool")?.unwrap_or(0);
        let tool = usize::try_from(tool).unwrap_or(0);
        Ok(match kind {
            PrintModeKind::Single => Some(tool.min(last)),
            _ if last == 0 => None,
            _ => Some(tool.clamp(1, last)),
        }
        .map(|tool| Self {
            kind,
            tool,
            filament: match kind {
                PrintModeKind::Single => tool,
                _ => 0,
            },
        }))
    }

    /// Whether the right head lays a copy.
    pub fn copies(&self) -> bool {
        self.kind != PrintModeKind::Single
    }

    /// The head that lays what the file says, from 0: the left one lays
    /// what the other copies.
    pub fn head(&self) -> usize {
        if self.copies() { 0 } else { self.tool }
    }

    /// What G-code calls it (`print_mode_gcode_name`).
    pub fn word(&self) -> &'static str {
        match self.kind {
            PrintModeKind::Single => "SINGLE",
            PrintModeKind::Copy => "COPY",
            PrintModeKind::Mirror => "MIRROR",
        }
    }

    /// What people call it.
    pub fn name(&self) -> &'static str {
        match self.kind {
            PrintModeKind::Single => "Single",
            PrintModeKind::Copy => "Copy",
            PrintModeKind::Mirror => "Mirror",
        }
    }

    /// The setting with the part of the bed the copy is laid on, which the
    /// left head keeps off; none in "Single".
    pub fn area_key(&self) -> Option<&'static str> {
        match self.kind {
            PrintModeKind::Single => None,
            PrintModeKind::Copy => Some("print_mode_copy_exclude_area"),
            PrintModeKind::Mirror => Some("print_mode_mirror_exclude_area"),
        }
    }

    /// The corners of that part, where the printer gives four or more
    /// (`print_mode_exclude_area`).
    pub fn area<'a>(&self, settings: &'a Settings) -> Option<&'a [String]> {
        (settings.texts(self.area_key()?)).filter(|corners| corners.len() >= 4)
    }

    /// `bed` (min x, min y, max x, max y) less that part: what the left head
    /// may move over. None where that part is not one strip along a side of
    /// the bed, or there is none.
    pub fn free_bed(&self, settings: &Settings, bed: [f64; 4]) -> Option<[f64; 4]> {
        const NEAR: f64 = 1e-4;
        let mut corners = Vec::new();
        for corner in self.area(settings)? {
            let (x, y) = corner.split_once('x')?;
            corners.push([x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?]);
        }
        let [a, b, c, d] = corners.iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
        );
        let near = |p: f64, q: f64| (p - q).abs() < NEAR;
        // All four corners of one box, and nothing else.
        let of_a_box = (corners.iter())
            .all(|[x, y]| (near(*x, a) || near(*x, c)) && (near(*y, b) || near(*y, d)))
            && [[a, b], [c, b], [c, d], [a, d]].iter().all(|[x, y]| {
                corners
                    .iter()
                    .any(|own| near(own[0], *x) && near(own[1], *y))
            });
        let [x0, y0, x1, y1] = bed;
        let deep = b <= y0 + NEAR && d >= y1 - NEAR;
        let wide = a <= x0 + NEAR && c >= x1 - NEAR;
        let left = match (deep, wide) {
            (true, false) if c >= x1 - NEAR => [x0, y0, a, y1],
            (true, false) if a <= x0 + NEAR => [c, y0, x1, y1],
            (false, true) if d >= y1 - NEAR => [x0, y0, x1, b],
            (false, true) if b <= y0 + NEAR => [x0, d, x1, y1],
            _ => return None,
        };
        (of_a_box && left[2] - left[0] > NEAR && left[3] - left[1] > NEAR).then_some(left)
    }

    /// Klipper's name for the part fan of the head that lays the copy, which
    /// is told every speed the left one's is (`print_mode_repeat_fan_name`).
    pub fn copy_fan(&self, settings: &Settings) -> Option<String> {
        if !self.copies() || settings.text("gcode_flavor") != Some("klipper") {
            return None;
        }
        (settings.texts("tool_part_fan_name")?.get(self.tool))
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(rest: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4", "0.4"], "gcode_flavor": "klipper",
                "tool_part_fan_name": ["fan0", " fan1 ", ""],
                "print_mode_copy_exclude_area": ["178x0", "360x0", "360x300", "178x300", "178x0"],
                "print_mode_mirror_exclude_area": ["138x0", "360x0", "360x300", "138x300"]{rest}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_mode_is_read_as_the_reference_reads_it() {
        let of = |rest: &str| {
            PrintMode::of(&printer(rest))
                .unwrap()
                .map(|mode| (mode.kind, mode.tool, mode.filament))
        };
        use PrintModeKind::*;
        assert_eq!(of(r#", "print_mode": "copy""#), None);
        let on = |mode: &str, tool: &str| {
            of(&format!(
                r#", "print_mode_support": "1", "print_mode": "{mode}", "print_mode_tool": "{tool}""#
            ))
        };
        assert_eq!(on("multi", "2"), None);
        assert_eq!(on("single", "0"), Some((Single, 0, 0)));
        assert_eq!(on("single", "2"), Some((Single, 2, 2)));
        assert_eq!(on("single", "9"), Some((Single, 2, 2)));
        assert_eq!(on("copy", "0"), Some((Copy, 1, 0)));
        assert_eq!(on("mirror", "2"), Some((Mirror, 2, 0)));
        let odd = printer(r#", "print_mode_support": "1", "print_mode": "both""#);
        assert!(PrintMode::of(&odd).is_err());
        // One nozzle lays no copy.
        let mut one = printer(r#", "print_mode_support": "1", "print_mode": "copy""#);
        one.insert("nozzle_diameter", crate::Value::One("0.4".into()));
        assert_eq!(PrintMode::of(&one).unwrap(), None);
    }

    #[test]
    fn the_copy_has_its_part_of_the_bed_and_its_fan() {
        let settings = printer("");
        let mode = |kind, tool| PrintMode {
            kind,
            tool,
            filament: 0,
        };
        let bed = [0.0, 0.0, 360.0, 300.0];
        let copy = mode(PrintModeKind::Copy, 1);
        assert_eq!(
            copy.free_bed(&settings, bed),
            Some([0.0, 0.0, 178.0, 300.0])
        );
        assert_eq!(copy.copy_fan(&settings), Some("fan1".into()));
        let mirror = mode(PrintModeKind::Mirror, 2);
        assert_eq!(
            mirror.free_bed(&settings, bed),
            Some([0.0, 0.0, 138.0, 300.0])
        );
        assert_eq!(mirror.copy_fan(&settings), None);
        let single = mode(PrintModeKind::Single, 1);
        assert_eq!(single.free_bed(&settings, bed), None);
        assert_eq!(single.copy_fan(&settings), None);
        // Not a strip along a side: no saying where the left head may go.
        for area in [
            r#"["100x0", "200x0", "200x300", "100x300"]"#,
            r#"["178x0", "360x0", "360x200", "178x200"]"#,
            r#"["178x0", "360x0", "300x300", "178x300"]"#,
            r#"["0x0"]"#,
        ] {
            let mut settings = printer("");
            let json = format!(r#"{{"area": {area}}}"#);
            let area = Settings::from_json(&json).unwrap();
            settings.insert(
                "print_mode_copy_exclude_area",
                area.get("area").unwrap().clone(),
            );
            assert_eq!(copy.free_bed(&settings, bed), None, "{json}");
        }
    }
}
