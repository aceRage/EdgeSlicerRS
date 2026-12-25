//! How long each layer of a finished G-code file takes and what
//! accelerations its moves are made at: what Preview colours a print by in
//! the "Layer Time" and "Acceleration" views (GCodeViewer.cpp, libvgcode
//! Layers.cpp and ViewerImpl.cpp).

use edge_config::Settings;
use edge_time::Limits;

use crate::toolpath::Toolpath;

/// The accelerations a stretch of moves is made at, in mm/s²: a print's
/// move at one or another of them by its kind (GCodeProcessor.cpp
/// `store_move_vertex`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accelerated {
    /// The first of the moves, as an index into [`Toolpath::moves`]; they
    /// go on to the next stretch's.
    pub first: usize,
    /// Of lines laid and of wipes.
    pub printing: f64,
    /// Of filament pulled back and given back.
    pub retracting: f64,
    pub travel: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pace {
    /// Seconds each of [`Toolpath::layers`] takes, planned as the time of
    /// the whole print is: from its layer change to the next one's, the
    /// first from where the start G-code ends and the last to the end of
    /// the file.
    pub layers: Vec<f64>,
    pub accelerations: Vec<Accelerated>,
}

/// The pace of `gcode`, which `path` was read from. None for a printer
/// whose firmware is not known, or a file that is not text.
pub fn pace(gcode: &[u8], path: &Toolpath, settings: &Settings) -> Option<Pace> {
    settings.get("gcode_flavor")?;
    let limits = Limits::from_settings(settings).ok()?;
    let text = std::str::from_utf8(gcode).ok()?;

    let estimate = edge_time::estimate(text, &limits, limits.own_model());
    let start = |layer: usize| {
        (path.layers.get(layer)).map_or(estimate.by_line.len(), |layer| {
            (layer.line.max(1) as usize - 1).min(estimate.by_line.len())
        })
    };
    let layers = (0..path.layers.len())
        .map(|layer| {
            let (from, to) = (start(layer), start(layer + 1));
            estimate.by_line[from..to.max(from)].iter().sum()
        })
        .collect();

    let set = edge_time::accelerations(text, &limits);
    let mut accelerations: Vec<Accelerated> = Vec::new();
    let mut at = 0;
    for (first, line) in path.lines.iter().enumerate() {
        while set
            .get(at + 1)
            .is_some_and(|next| next.line <= *line as usize)
        {
            at += 1;
        }
        let Some(now) = set.get(at) else { break };
        let now = Accelerated {
            first,
            printing: now.printing,
            retracting: now.retracting,
            travel: now.travel,
        };
        if accelerations
            .last()
            .is_none_or(|last| Accelerated { first, ..*last } != now)
        {
            accelerations.push(now);
        }
    }
    Some(Pace {
        layers,
        accelerations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_toolpath;

    fn marlin() -> Settings {
        Settings::from_json(
            r#"{"gcode_flavor": "marlin2",
                "machine_max_acceleration_extruding": ["1000"],
                "machine_max_acceleration_travel": ["2000"],
                "machine_max_acceleration_retracting": ["1500"],
                "machine_max_jerk_x": ["0"], "machine_max_jerk_y": ["0"]}"#,
        )
        .unwrap()
    }

    /// Each stretch stops at its end (`M400` and a wait), so its time can
    /// be told by hand: a line of 100 mm at 100 mm/s and 1000 mm/s² takes
    /// 0.1 s to speed up, 0.1 s to stop and 0.9 s between, 1.1 s.
    const FILE: &[u8] = b"M83\n\
        ;TYPE:Custom\n\
        G1 X0 Y0 Z0.2 F6000\n\
        G4 S30\n\
        G1 X100 E5\n\
        ;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n\
        ;TYPE:Outer wall\n;WIDTH:0.42\n\
        G4 S0\n\
        G1 X0 E5\n\
        G4 S2\n\
        ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\n\
        G4 S3\n\
        M204 P500\n\
        G1 X100 E5\n\
        G1 E-1 F1800\n\
        G4 S1\n";

    #[test]
    fn a_layer_takes_from_its_change_to_the_next() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        assert_eq!(pace.layers.len(), 2);
        // Not the 30 s and the line of the start G-code.
        assert!((pace.layers[0] - (1.1 + 2.0)).abs() < 1e-3, "{pace:?}");
        // 100 mm/s reached at 500 mm/s² takes 0.2 s and 10 mm at each
        // end: 1.2 s, and the waits before and after it; the retraction of
        // 1 mm at 30 mm/s and 1500 mm/s² takes 0.02 s at each end and 0.4
        // mm at speed.
        let second = 3.0 + 1.2 + (0.04 + 0.4 / 30.0) + 1.0;
        assert!((pace.layers[1] - second).abs() < 2e-3, "{pace:?}");
        // No firmware known, no times.
        assert_eq!(super::pace(FILE, &path, &Settings::default()), None);
    }

    #[test]
    fn a_move_has_the_acceleration_set_before_it() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        let of = |printing, first| Accelerated {
            first,
            printing,
            retracting: 1500.0,
            travel: 2000.0,
        };
        let first = (path.moves.iter())
            .position(|step| step.layer == 1)
            .unwrap();
        assert_eq!(pace.accelerations, [of(1000.0, 0), of(500.0, first)]);
    }
}
