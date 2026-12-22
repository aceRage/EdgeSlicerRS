//! Says in what two prints of one project differ, in a few lines each and
//! only where the difference is more than rounding or a path begun
//! elsewhere: what a batch of random settings is judged by (`random.rs`).
//! The full account of one project is the ordinary report's (`main.rs`).

use std::collections::BTreeSet;

use crate::gcode::{How, Print, parse};

/// One difference: what it is in, which two runs of a batch can be
/// matched by, and by how much.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub what: String,
    pub detail: String,
}

/// Path shorter than this, in mm, is too little to judge a feature by.
const LITTLE: f64 = 100.0;

/// A print and the time the reference's estimator gives it, in seconds.
pub struct Judged {
    print: Print,
    seconds: Option<f64>,
}

impl Judged {
    pub fn new(text: &str) -> Judged {
        let limits = edge_time::Limits::from_gcode(text);
        Judged {
            print: parse(text, None),
            seconds: limits.map(|limits| {
                edge_time::estimate(text, &limits, edge_time::Model::Reference).seconds
            }),
        }
    }
}

/// Everything `ours` differs from `reference` in.
pub fn differences(reference: &Judged, ours: &Judged) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut say = |what: String, detail: String| found.push(Finding { what, detail });
    // Apart by more than a share of the reference's and more than a floor.
    let apart = |r: f64, o: f64, share: f64, floor: f64| {
        let gap = (r - o).abs();
        gap > floor && gap > share * r.abs()
    };
    let (rt, ot) = (reference.seconds, ours.seconds);
    let (reference, ours) = (&reference.print, &ours.print);

    let (r, o) = (reference.layers.len(), ours.layers.len());
    if r != o {
        say("layer count".into(), format!("{r} / {o}"));
    } else if let Some((index, (r, o))) = (reference.layers.iter().zip(&ours.layers).enumerate())
        .find(|(_, (r, o))| (r.z - o.z).abs() > 2e-3)
    {
        say(
            "layer heights".into(),
            format!("layer {index} at {:.3} / {:.3} mm", r.z, o.z),
        );
    }

    let (r, o) = (reference.total(), ours.total());
    if apart(r.filament_mm, o.filament_mm, 0.01, 5.0) {
        say(
            "filament".into(),
            format!("{:.0} / {:.0} mm", r.filament_mm, o.filament_mm),
        );
    }
    let all = r.length_mm;
    let (rf, of) = (reference.features(), ours.features());
    for name in rf.keys().chain(of.keys()).collect::<BTreeSet<_>>() {
        let length = |features: &std::collections::BTreeMap<String, crate::gcode::Stat>| {
            features.get(name).map_or(0.0, |stat| stat.length_mm)
        };
        let (r, o) = (length(&rf), length(&of));
        if apart(r, o, 0.03, LITTLE.max(0.003 * all)) {
            say(format!("length of {name}"), format!("{r:.0} / {o:.0} mm"));
        }
    }

    for (where_, reference, ours) in [
        (", first layer", &reference.how_first, &ours.how_first),
        ("", &reference.how, &ours.how),
    ] {
        for (name, r) in reference {
            let Some(o) = ours.get(name) else { continue };
            if name == "Custom" || r.length_mm < LITTLE || o.length_mm < LITTLE {
                continue;
            }
            type Measure = (&'static str, fn(&How) -> f64, f64, f64, &'static str);
            let measures: [Measure; 5] = [
                ("speed", How::speed, 0.05, 2.0, "mm/s"),
                ("width", How::width, 0.02, 0.006, "mm"),
                ("flow", How::mm3_per_mm, 0.02, 0.0005, "mm3 per mm"),
                ("acceleration", How::acceleration, 0.05, 10.0, "mm/s2"),
                ("fan", How::fan, 0.0, 5.0, "%"),
            ];
            for (measure, of, share, floor, unit) in measures {
                let (r, o) = (of(r), of(o));
                if apart(r, o, share, floor) {
                    let digits = if r.max(o) < 2.0 { 3 } else { 0 };
                    say(
                        format!("{measure} of {name}{where_}"),
                        format!("{r:.digits$} / {o:.digits$} {unit}"),
                    );
                }
            }
        }
    }

    // The way between lines is worked out differently on purpose here and
    // there, so only a large change counts.
    if apart(reference.travel_mm, ours.travel_mm, 0.25, 500.0) {
        say(
            "travel".into(),
            format!("{:.0} / {:.0} mm", reference.travel_mm, ours.travel_mm),
        );
    }
    let (r, o) = (reference.retractions, ours.retractions);
    if apart(r as f64, o as f64, 0.25, 20.0) {
        say("retractions".into(), format!("{r} / {o}"));
    }
    if reference.temperatures != ours.temperatures {
        say(
            "temperatures".into(),
            format!(
                "{} / {} set while printing",
                reference.temperatures.len(),
                ours.temperatures.len()
            ),
        );
    }
    if let (Some(r), Some(o)) = (rt, ot)
        && apart(r, o, 0.04, 10.0)
    {
        say("print time".into(), format!("{r:.0} / {o:.0} s"));
    }
    found
}

/// Mistakes made on purpose in a G-code file, each with the name of what
/// it spoils. A judge that lets one through is no judge: every batch
/// plants them in each project's own file first, and stops if one of
/// them is not found.
pub fn planted(text: &str) -> Vec<(&'static str, String)> {
    let each = |change: &dyn Fn(&str) -> String| {
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            out += &change(line);
            out.push('\n');
        }
        out
    };
    // The number after `letter` on moves that lay plastic, scaled.
    let scaled = |line: &str, letter: char, by: f64| {
        line.split(' ')
            .map(|word| {
                match word
                    .strip_prefix(letter)
                    .and_then(|n| n.parse::<f64>().ok())
                {
                    Some(n) if n > 0.0 => format!("{letter}{:.5}", n * by),
                    _ => word.to_owned(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let is_move = |line: &str| line.starts_with("G1 ") || line.starts_with("G0 ");
    let layers = |text: &str| {
        text.lines()
            .filter(|line| matches!(*line, ";LAYER_CHANGE" | "; CHANGE_LAYER"))
            .count()
    };
    let middle = layers(text) / 2;
    let without_layer = {
        let mut layer = 0;
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            if matches!(line, ";LAYER_CHANGE" | "; CHANGE_LAYER") {
                layer += 1;
            }
            if layer != middle.max(1) {
                out += line;
                out.push('\n');
            }
        }
        out
    };
    vec![
        ("a layer left out", without_layer),
        (
            "3% too much plastic",
            each(&|line| {
                if is_move(line) {
                    scaled(line, 'E', 1.03)
                } else {
                    line.to_owned()
                }
            }),
        ),
        (
            "every speed 10% up",
            each(&|line| {
                if is_move(line) {
                    scaled(line, 'F', 1.1)
                } else {
                    line.to_owned()
                }
            }),
        ),
        (
            "lines said to be 5% wider",
            each(&|line| {
                for tag in [";WIDTH:", "; LINE_WIDTH: "] {
                    if let Some(width) = line.strip_prefix(tag).and_then(|w| w.parse::<f64>().ok())
                    {
                        return format!("{tag}{:.5}", width * 1.05);
                    }
                }
                line.to_owned()
            }),
        ),
        (
            "outer walls called inner walls",
            each(&|line| {
                line.replace("TYPE:Outer wall", "TYPE:Inner wall")
                    .replace("FEATURE: Outer wall", "FEATURE: Inner wall")
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twenty layers of two squares, a wall inside a wall.
    fn print() -> String {
        let mut text = String::from("M83\n");
        for layer in 1..=20 {
            text += &format!(";LAYER_CHANGE\n;Z:{:.2}\n", 0.2 * f64::from(layer));
            for (name, half, speed) in [("Outer wall", 10, 3000), ("Inner wall", 9, 6000)] {
                text += &format!(";TYPE:{name}\n;WIDTH:0.45\nG1 X{half} Y{half} F9000\n");
                text += &format!("G1 F{speed}\n");
                for (x, y) in [(-1, 1), (-1, -1), (1, -1), (1, 1)] {
                    text += &format!("G1 X{} Y{} E0.8\n", x * half, y * half);
                }
            }
        }
        text
    }

    #[test]
    fn a_print_does_not_differ_from_itself() {
        let text = print();
        assert_eq!(
            differences(&Judged::new(&text), &Judged::new(&text)),
            Vec::new()
        );
    }

    #[test]
    fn every_planted_mistake_is_found() {
        let text = print();
        let right = Judged::new(&text);
        for (name, spoiled) in planted(&text) {
            let found = differences(&right, &Judged::new(&spoiled));
            assert!(!found.is_empty(), "{name} was not found");
        }
        let speed = differences(&right, &Judged::new(&planted(&text)[2].1));
        assert!(speed.iter().any(|f| f.what == "speed of Outer wall"));
    }
}
