//! Says in what two prints of one project differ, in a few lines each and
//! only where the difference is more than rounding or a path begun
//! elsewhere: what a batch of random settings is judged by (`random.rs`).
//! The full account of one project is the ordinary report's (`main.rs`).

use std::{
    collections::BTreeSet,
    hash::{Hash as _, Hasher as _},
};

use crate::gcode::{How, Print, parse};

/// One difference: what it is in, which two runs of a batch can be
/// matched by, and by how much.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub what: String,
    pub detail: String,
    /// How far this engine is off, as a share of the reference's; 0 for
    /// what is no amount.
    pub gap: f64,
}

/// How far apart an amount may be, as a share of the reference's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub length: f64,
    pub time: f64,
}

impl Tolerance {
    /// For settings drawn at random, a few at a time.
    pub const LOOSE: Self = Self {
        length: 0.03,
        time: 0.04,
    };
    /// For one setting's choices, each held against the same project.
    pub const CLOSE: Self = Self {
        length: 0.02,
        time: 0.02,
    };
}

/// Path shorter than this, in mm, is too little to judge a feature by.
const LITTLE: f64 = 100.0;

/// A print and the time the reference's estimator gives it, in seconds.
pub struct Judged {
    print: Print,
    seconds: Option<f64>,
    /// Stands for every command of the file, without its comments and
    /// progress reports: two files of one slicer with the same print the same.
    pub commands: u64,
    /// Every line that is no move and no report of progress, once each:
    /// temperatures, pressure advance, limits. How fast the fan turns goes by
    /// how long a layer takes, and is judged by what it comes to.
    pub others: BTreeSet<String>,
}

fn others(text: &str) -> BTreeSet<String> {
    const MOVES: [&str; 11] = [
        "G0", "G1", "G2", "G3", "G4", "G10", "G11", "G92", "M73", "M106", "M107",
    ];
    (text.lines())
        .map(|line| line.split(';').next().unwrap_or("").trim())
        .filter(|code| {
            code.split_whitespace()
                .next()
                .is_some_and(|word| !MOVES.contains(&word))
        })
        .map(str::to_owned)
        .collect()
}

/// What the reference's file says and this engine's does not, and the other
/// way round, of the lines that a changed setting brought
/// ([`Judged::others`]).
pub fn told_otherwise(reference: &BTreeSet<String>, ours: &BTreeSet<String>) -> Option<Finding> {
    let only = |a: &BTreeSet<String>, b: &BTreeSet<String>| -> String {
        let lines: Vec<&str> = a.difference(b).map(String::as_str).collect();
        match lines.len() {
            0 => "nothing".into(),
            1..=3 => lines.join(" | "),
            more => format!("{} and {} more", lines[..2].join(" | "), more - 2),
        }
    };
    (reference != ours).then(|| Finding {
        what: "other commands".into(),
        detail: format!("{} / {}", only(reference, ours), only(ours, reference)),
        gap: 0.0,
    })
}

/// See [`Judged::commands`]. "E.5" and "E0.50" are one number: the reference
/// writes a smooth spiral with another formatter than the rest.
fn commands(text: &str) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    for line in text.lines() {
        let code = line.split(';').next().unwrap_or("").trim();
        if !code.is_empty() && !code.starts_with("M73 ") {
            for word in code.split_whitespace() {
                let (letter, number) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
                match number.parse::<f64>() {
                    Ok(number) => (letter, number.to_bits()).hash(&mut hasher),
                    Err(_) => word.hash(&mut hasher),
                }
            }
        }
    }
    hasher.finish()
}

impl Judged {
    pub fn new(text: &str) -> Judged {
        let limits = edge_time::Limits::from_gcode(text);
        Judged {
            print: parse(text, None),
            commands: commands(text),
            others: others(text),
            seconds: limits.map(|limits| {
                edge_time::estimate(text, &limits, edge_time::Model::Reference).seconds
            }),
        }
    }
}

/// Everything `ours` differs from `reference` in.
pub fn differences(reference: &Judged, ours: &Judged, within: Tolerance) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut say = |what: String, detail: String, gap: f64| {
        found.push(Finding { what, detail, gap });
    };
    let off = |r: f64, o: f64| if r == 0.0 { 1.0 } else { (o - r) / r.abs() };
    // Apart by more than a share of the reference's and more than a floor.
    let apart = |r: f64, o: f64, share: f64, floor: f64| {
        let gap = (r - o).abs();
        gap > floor && gap > share * r.abs()
    };
    let (rt, ot) = (reference.seconds, ours.seconds);
    let (reference, ours) = (&reference.print, &ours.print);

    let (r, o) = (reference.layers.len(), ours.layers.len());
    if r != o {
        say(
            "layer count".into(),
            format!("{r} / {o}"),
            off(r as f64, o as f64),
        );
    } else if let Some((index, (r, o))) = (reference.layers.iter().zip(&ours.layers).enumerate())
        .find(|(_, (r, o))| (r.z - o.z).abs() > 2e-3)
    {
        say(
            "layer heights".into(),
            format!("layer {index} at {:.3} / {:.3} mm", r.z, o.z),
            0.0,
        );
    }

    let (r, o) = (reference.total(), ours.total());
    if apart(r.filament_mm, o.filament_mm, 0.01, 5.0) {
        say(
            "filament".into(),
            format!("{:.0} / {:.0} mm", r.filament_mm, o.filament_mm),
            off(r.filament_mm, o.filament_mm),
        );
    }
    let all = r.length_mm;
    let (rf, of) = (reference.features(), ours.features());
    for name in rf.keys().chain(of.keys()).collect::<BTreeSet<_>>() {
        let length = |features: &std::collections::BTreeMap<String, crate::gcode::Stat>| {
            features.get(name).map_or(0.0, |stat| stat.length_mm)
        };
        let (r, o) = (length(&rf), length(&of));
        if apart(r, o, within.length, LITTLE.max(0.003 * all)) {
            let detail = format!("{r:.0} / {o:.0} mm");
            say(format!("length of {name}"), detail, off(r, o));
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
                        off(r, o),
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
            off(reference.travel_mm, ours.travel_mm),
        );
    }
    let (r, o) = (reference.retractions, ours.retractions);
    if apart(r as f64, o as f64, 0.25, 20.0) {
        let detail = format!("{r} / {o}");
        say("retractions".into(), detail, off(r as f64, o as f64));
    }
    let (r, o) = (reference.tool_changes, ours.tool_changes);
    if r != o {
        let detail = format!("{r} / {o}");
        say("tool changes".into(), detail, off(r as f64, o as f64));
    }
    if reference.temperatures != ours.temperatures {
        say(
            "temperatures".into(),
            format!(
                "{} / {} set while printing",
                reference.temperatures.len(),
                ours.temperatures.len()
            ),
            0.0,
        );
    }
    if let (Some(r), Some(o)) = (rt, ot)
        && apart(r, o, within.time, 10.0)
    {
        let detail = format!("{r:.0} / {o:.0} s");
        say("print time".into(), detail, off(r, o));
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
            differences(&Judged::new(&text), &Judged::new(&text), Tolerance::CLOSE),
            Vec::new()
        );
    }

    #[test]
    fn a_file_is_the_same_to_print_whatever_its_comments_say() {
        let text = print();
        let same = Judged::new(&format!("; made today\nM73 P1 R2\n{text}"));
        assert_eq!(same.commands, Judged::new(&text).commands);
        let written = Judged::new(&text.replace("E0.8", "E.80"));
        assert_eq!(written.commands, Judged::new(&text).commands);
        let other = Judged::new(&text.replacen("E0.8", "E0.81", 1));
        assert_ne!(other.commands, Judged::new(&text).commands);
    }

    #[test]
    fn tool_changes_are_counted_and_how_far_off_an_amount_is_is_said() {
        let text = print();
        let changed = text.replace(";Z:0.80", ";Z:0.80\nT1\nT255\nT1\nT0");
        let (one, other) = (Judged::new(&changed), Judged::new(&text));
        let found = differences(&one, &other, Tolerance::CLOSE);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].what.as_str(), found[0].gap),
            ("tool changes", -1.0)
        );
        assert_eq!(found[0].detail, "2 / 0");
    }

    #[test]
    fn a_command_only_one_of_them_has_is_told() {
        let of = |text: &str| Judged::new(text).others;
        let base = of("G1 X1\nM104 S200\nM204 S500 ; walls\nM106 S20\n");
        assert_eq!(base.len(), 2);
        let (there, here) = (of("M104 S200\nM104 S210\n"), of("M104 S200\nM106 S9\n"));
        assert_eq!(told_otherwise(&(&here - &base), &(&here - &base)), None);
        let found = told_otherwise(&(&there - &base), &(&here - &base)).unwrap();
        assert_eq!(found.detail, "M104 S210 / nothing");
    }

    #[test]
    fn every_planted_mistake_is_found() {
        let text = print();
        let right = Judged::new(&text);
        for (name, spoiled) in planted(&text) {
            let found = differences(&right, &Judged::new(&spoiled), Tolerance::LOOSE);
            assert!(!found.is_empty(), "{name} was not found");
        }
        let speed = differences(&right, &Judged::new(&planted(&text)[2].1), Tolerance::LOOSE);
        assert!(speed.iter().any(|f| f.what == "speed of Outer wall"));
    }
}
