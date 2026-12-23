//! Pressure advance by how fast plastic is laid and how hard the printer
//! accelerates, instead of one value for all of a filament
//! (`adaptive_pressure_advance`): a port of GCode/AdaptivePAProcessor.cpp,
//! GCode/AdaptivePAInterpolator.cpp and GCode/PchipInterpolatorHelper.cpp.
//!
//! The writer leaves a mark where the value is to be looked at again (GCode.cpp
//! `_extrude`, "Dynamic PA"): at the start of every wall and line, where a
//! wall turns into another kind on the way and, with
//! `adaptive_pressure_advance_overhangs`, wherever the speed or the flow
//! changes. What speed the lines after it go at is only known when the layer
//! has been slowed to cool and its speeds smoothed, so the marks are read
//! last, a layer at a time, and the value written in their place where it is
//! another than the one in force.
//!
//! Not as the reference, on purpose:
//! - The flow averaged over a wall counts the flow ratios, as that of a
//!   single line does there: the reference leaves them out of the average.
//! - The speed is looked for from the mark on. The reference starts from the
//!   speed before it unless the very next line sets another, so a fan command
//!   in between has a slow wall after fast fill take the fill's.
//! - Measurements that can't be used, which the settings' own default of
//!   `0,0,0` twice is too, leave the filament its own value. The reference
//!   warns, and prints with the 0 such a list comes to.
//! - It is done in vase mode too, where the reference leaves its marks in
//!   the file unread.

use crate::calib::{AdvanceFirmware, pressure_advance_line};

/// Values closer than this are one (libslic3r.h `EPSILON`).
const EPSILON: f64 = 1e-4;

/// What a filament's pressure advance goes by.
#[derive(Clone, Debug, PartialEq)]
pub struct AdaptiveAdvance {
    /// None where the measurements can't be used.
    pub model: Option<AdvanceModel>,
    /// The value for bridges and walls over air; 0 for the model's
    /// (`adaptive_pressure_advance_bridges`).
    pub bridges: f64,
    /// Looked at again within a wall or line, wherever its speed or flow
    /// changes (`adaptive_pressure_advance_overhangs`).
    pub within: bool,
}

/// A cubic through points that never overshoots them
/// (PchipInterpolatorHelper.cpp): level beyond both ends.
#[derive(Clone, Debug, PartialEq)]
struct Curve {
    points: Vec<(f64, f64)>,
    slopes: Vec<f64>,
}

impl Curve {
    /// Through points in order. Two at the same place, as where a flow was
    /// measured twice, leave a step no wider than nothing, which [`Self::at`]
    /// never looks into.
    fn through(points: Vec<(f64, f64)>) -> Self {
        let steps: Vec<(f64, f64)> = (points.windows(2))
            .map(|pair| {
                let across = pair[1].0 - pair[0].0;
                (across, (pair[1].1 - pair[0].1) / across)
            })
            .collect();
        let mut slopes = vec![0.0; points.len()];
        if let (Some(first), Some(last)) = (steps.first(), steps.last()) {
            slopes[0] = first.1;
            slopes[points.len() - 1] = last.1;
        }
        for (at, pair) in steps.windows(2).enumerate() {
            let ((h0, d0), (h1, d1)) = (pair[0], pair[1]);
            if d0 * d1 > 0.0 {
                let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                slopes[at + 1] = (w1 + w2) / (w1 / d0 + w2 / d1);
            }
        }
        Self { points, slopes }
    }

    fn at(&self, x: f64) -> f64 {
        let (first, last) = (self.points[0], self.points[self.points.len() - 1]);
        if x <= first.0 {
            return first.1;
        }
        if x >= last.0 {
            return last.1;
        }
        let i = self.points.partition_point(|point| point.0 < x) - 1;
        let ((x0, y0), (x1, y1)) = (self.points[i], self.points[i + 1]);
        let across = x1 - x0;
        let t = (x - x0) / across;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * across * self.slopes[i]
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * across * self.slopes[i + 1]
    }
}

/// The pressure advance measured at some flows and accelerations
/// (`adaptive_pressure_advance_model`).
#[derive(Clone, Debug, PartialEq)]
pub struct AdvanceModel {
    /// By flow in mm³/s, for each acceleration in mm/s² that was measured
    /// at two flows or more, from the least.
    by_acceleration: Vec<(f64, Curve)>,
}

impl AdvanceModel {
    /// Reads the measurements, one a line: the value, the flow and the
    /// acceleration. An error says which line is no measurement
    /// (AdaptivePAProcessor.cpp `validate_adaptive_pa_model`).
    pub fn read(text: &str) -> Result<Self, String> {
        let mut measured: Vec<[f64; 3]> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let wrong = |what: &str| format!("line {}: {what}", index + 1);
            let values: Vec<f64> = (line.split(','))
                .map(|word| word.trim().parse().ok().filter(|v: &f64| *v >= 0.0))
                .collect::<Option<_>>()
                .ok_or_else(|| wrong("not a number"))?;
            let [advance, flow, acceleration] = values[..] else {
                return Err(wrong("not three values"));
            };
            if advance >= 2.0 {
                return Err(wrong("the pressure advance is not below 2"));
            }
            if flow <= advance {
                return Err(wrong("the flow is not above the pressure advance"));
            }
            if acceleration <= flow {
                return Err(wrong("the acceleration is not above the flow"));
            }
            measured.push([acceleration, flow, advance]);
        }
        measured.sort_by(|a, b| {
            (a.iter().zip(b))
                .map(|(a, b)| a.total_cmp(b))
                .find(|order| order.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let by_acceleration: Vec<(f64, Curve)> = (measured.chunk_by(|a, b| a[0] == b[0]))
            .filter(|own| own.len() > 1)
            .map(|own| {
                let points = own.iter().map(|[_, flow, advance]| (*flow, *advance));
                (own[0][0], Curve::through(points.collect()))
            })
            .collect();
        if by_acceleration.is_empty() {
            return Err("no acceleration has values for two flows".to_owned());
        }
        Ok(Self { by_acceleration })
    }

    /// The pressure advance at a flow and an acceleration, to three places.
    pub fn at(&self, flow: f64, acceleration: f64) -> f64 {
        let points: Vec<(f64, f64)> = (self.by_acceleration.iter())
            .map(|(acceleration, by_flow)| (*acceleration, by_flow.at(flow)))
            .collect();
        let found = match points[..] {
            [(_, only)] => only,
            _ => Curve::through(points).at(acceleration),
        };
        (found * 1000.0).round() / 1000.0
    }
}

const MARK: &str = ";_ADVANCE:";

/// Where the pressure advance is to be looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) tool: usize,
    /// In mm³ for each mm.
    pub(crate) flow: f64,
    /// In mm/s².
    pub(crate) acceleration: f64,
    /// A bridge or a wall over air.
    pub(crate) bridge: bool,
    /// Something else begins here: what is before looks no further ahead.
    pub(crate) begins: bool,
    /// Goes by the speed right after it, not by the highest up to the next
    /// move or mark: a wall over air, or one that is slowed here.
    pub(crate) slow: bool,
}

impl Mark {
    /// The line that says so, which [`Advancer::layer`] takes out again.
    pub(crate) fn line(&self) -> String {
        format!(
            "{MARK}{},{},{},{},{},{}\n",
            self.tool,
            self.flow,
            self.acceleration,
            u8::from(self.bridge),
            u8::from(self.begins),
            u8::from(self.slow)
        )
    }

    fn read(line: &str) -> Option<Self> {
        let words: Vec<&str> = line.strip_prefix(MARK)?.trim_end().split(',').collect();
        let [tool, flow, acceleration, bridge, begins, slow] = words[..] else {
            return None;
        };
        Some(Self {
            tool: tool.parse().ok()?,
            flow: flow.parse().ok()?,
            acceleration: acceleration.parse().ok()?,
            bridge: bridge == "1",
            begins: begins == "1",
            slow: slow == "1",
        })
    }
}

/// What a filament is printed with.
#[derive(Clone, Debug)]
pub(crate) struct Tool {
    pub(crate) asked: Option<AdaptiveAdvance>,
    /// Its one value, for where the model has none.
    pub(crate) own: f64,
    pub(crate) firmware: AdvanceFirmware,
}

/// A move's feedrate and whether it goes across the bed, laying plastic.
struct Move {
    feedrate: Option<f64>,
    across: bool,
    lays: bool,
}

fn moved(line: &str) -> Option<Move> {
    let code = line.split(';').next().unwrap_or_default();
    let mut words = code.split_ascii_whitespace();
    if !matches!(words.next(), Some("G0" | "G1" | "G2" | "G3")) {
        return None;
    }
    let mut found = Move {
        feedrate: None,
        across: false,
        lays: false,
    };
    for word in words {
        let Some(letter) = word.chars().next() else {
            continue;
        };
        let value = || word[letter.len_utf8()..].parse::<f64>().ok();
        match letter {
            'F' => found.feedrate = value().filter(|feedrate| *feedrate > 0.0),
            'X' | 'Y' => found.across = true,
            'E' => found.lays = value().is_some_and(|feed| feed > 0.0),
            _ => {}
        }
    }
    Some(found)
}

/// Writes the pressure advance where the marks are.
pub(crate) struct Advancer {
    tools: Vec<Tool>,
    /// In mm/min, what moves go at that do not say.
    feedrate: f64,
    /// The value in force and whose it is; none before the first and after
    /// anything else set one.
    set: Option<(usize, f64)>,
}

impl Advancer {
    /// None where no filament asks for it.
    pub(crate) fn new(tools: Vec<Tool>) -> Option<Self> {
        (tools.iter().any(|tool| tool.asked.is_some())).then_some(Self {
            tools,
            feedrate: 0.0,
            set: None,
        })
    }

    /// Goes by text that has no marks and is written as it is: the start of
    /// the file, or what goes between two copies, where a tool change sets
    /// the filament's own value.
    pub(crate) fn pass(&mut self, text: &[u8]) {
        self.layer(&String::from_utf8_lossy(text));
    }

    /// A layer's text with the marks read and taken out.
    pub(crate) fn layer(&mut self, text: &str) -> String {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let mut out = String::with_capacity(text.len());
        for (at, line) in lines.iter().enumerate() {
            if let Some(mark) = Mark::read(line) {
                let value = self.value(&mark, &lines[at + 1..]);
                let same = self
                    .set
                    .is_some_and(|(tool, set)| tool == mark.tool && (set - value).abs() <= EPSILON);
                if !same {
                    out.push_str(&pressure_advance_line(
                        value,
                        self.tools[mark.tool].firmware,
                    ));
                    self.set = Some((mark.tool, value));
                }
                continue;
            }
            if let Some(feedrate) = moved(line).and_then(|to| to.feedrate) {
                self.feedrate = feedrate;
            } else if crate::sets_pressure_advance(line) {
                // A tool change, the prime tower or the printer's own G-code.
                self.set = None;
            }
            out.push_str(line);
        }
        out
    }

    fn value(&self, mark: &Mark, ahead: &[&str]) -> f64 {
        let tool = &self.tools[mark.tool];
        let Some(asked) = &tool.asked else {
            return tool.own;
        };
        if mark.bridge && asked.bridges > EPSILON {
            return asked.bridges;
        }
        let Some(model) = &asked.model else {
            return tool.own;
        };
        model.at(mark.flow * self.speed(mark, ahead), mark.acceleration)
    }

    /// The speed in mm/s what a mark is for goes at.
    fn speed(&self, mark: &Mark, ahead: &[&str]) -> f64 {
        let mut feedrate = self.feedrate;
        let mut most: Option<f64> = None;
        for line in ahead {
            if line.contains("WIPE") || Mark::read(line).is_some_and(|next| next.begins) {
                break;
            }
            let Some(to) = moved(line) else {
                continue;
            };
            feedrate = to.feedrate.unwrap_or(feedrate);
            if to.across && to.lays {
                most = Some(most.map_or(feedrate, |most| most.max(feedrate)));
                if mark.slow {
                    break;
                }
            } else if to.across && most.is_some() {
                break;
            }
        }
        most.unwrap_or(feedrate) / 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEASURED: &str = "0.04,3.96,3000\n0.033,3.96,10000\n0.029,7.91,3000\n0.026,7.91,10000";

    #[test]
    fn a_curve_goes_through_its_points_and_never_past_them() {
        // By hand: slopes -1 and -3 over lengths 1 and 1, so the middle's is
        // 6 / (3 / -1 + 3 / -3) = -1.5; halfway along the first piece
        // (y0 + y1) / 2 + (s0 - s1) / 8 = 3.5 + 0.0625.
        let curve = Curve::through(vec![(0.0, 4.0), (1.0, 3.0), (2.0, 0.0)]);
        assert_eq!(curve.slopes, [-1.0, -1.5, -3.0]);
        assert!((curve.at(0.5) - 3.5625).abs() < 1e-12);
        for (x, y) in [(-1.0, 4.0), (0.0, 4.0), (1.0, 3.0), (2.0, 0.0), (9.0, 0.0)] {
            assert_eq!(curve.at(x), y);
        }
        // Turning about, it is level at the turn.
        let turning = Curve::through(vec![(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]);
        assert_eq!(turning.slopes[1], 0.0);
    }

    #[test]
    fn measurements_give_a_value_between_them() {
        // The example in the setting's own help (PrintConfig.cpp).
        let model = AdvanceModel::read(MEASURED).unwrap();
        assert_eq!(model.at(3.96, 3000.0), 0.04);
        assert_eq!(model.at(7.91, 10000.0), 0.026);
        assert_eq!(model.at(1.0, 500.0), 0.04);
        // Between two points a line: 5.935 is halfway, 0.0345 and 0.0295,
        // and 6500 halfway between those.
        assert_eq!(model.at(5.935, 6500.0), 0.032);
        // One acceleration serves for all.
        let one = AdvanceModel::read("0.04, 4, 3000\n\n0.02, 8, 3000\n0.5, 9, 5000").unwrap();
        assert_eq!(one.at(6.0, 20000.0), 0.03);
    }

    /// AdaptivePAInterpolator.cpp keeps both, and the step between them is
    /// as wide as nothing: up to the flow the curve ends at the lower value,
    /// beyond it it starts from the higher. By hand, level at both and with
    /// slopes of -0.0075 and -0.0025 at the ends: halfway to the first
    /// 0.035 - 0.00375, and to the last 0.025 + 0.00125.
    #[test]
    fn a_flow_measured_twice_is_a_step_in_the_curve() {
        let text = "0.05,4,3000\n0.03,8,3000\n0.02,8,3000\n0.02,12,3000";
        let model = AdvanceModel::read(text).unwrap();
        for (flow, value) in [(6.0, 0.031), (8.0, 0.02), (8.001, 0.03), (10.0, 0.026)] {
            assert_eq!(model.at(flow, 3000.0), value, "{flow}");
        }
        // At an end of the curve (0.035 + 0.00375 halfway), and with nothing else.
        let model = AdvanceModel::read("0.05,4,3000\n0.04,4,3000\n0.02,8,3000").unwrap();
        assert_eq!((model.at(4.0, 1.0), model.at(6.0, 1.0)), (0.04, 0.039));
        let model = AdvanceModel::read("0.05,4,3000\n0.04,4,3000").unwrap();
        assert_eq!((model.at(4.0, 1.0), model.at(5.0, 1.0)), (0.04, 0.05));
    }

    #[test]
    fn what_is_no_measurement_is_said() {
        for (text, said) in [
            ("0,0,0\n0,0,0", "line 1: the flow"),
            ("0.04,3.96,3000\n0.03,x,3000", "line 2: not a number"),
            ("0.04,3.96", "line 1: not three"),
            ("2.5,3.96,3000", "line 1: the pressure advance"),
            ("0.04,3.96,2", "line 1: the acceleration"),
            ("0.04,3.96,3000", "no acceleration"),
            ("", "no acceleration"),
        ] {
            let error = AdvanceModel::read(text).unwrap_err();
            assert!(error.starts_with(said), "{text}: {error}");
        }
    }

    fn advancer(bridges: f64) -> Advancer {
        let tool = Tool {
            asked: Some(AdaptiveAdvance {
                // 0.05 less a hundredth for each mm³/s, up to 4.
                model: Some(AdvanceModel::read("0.05,0.1,100\n0.011,4,100").unwrap()),
                bridges,
                within: true,
            }),
            own: 0.02,
            firmware: AdvanceFirmware::Klipper,
        };
        let plain = Tool {
            asked: None,
            ..tool.clone()
        };
        Advancer::new(vec![tool, plain]).unwrap()
    }

    fn mark(flow: f64) -> Mark {
        Mark {
            tool: 0,
            flow,
            acceleration: 1000.0,
            bridge: false,
            begins: true,
            slow: false,
        }
    }

    /// The values a text comes out with.
    fn values(advancer: &mut Advancer, text: &str) -> Vec<f64> {
        let out = advancer.layer(text);
        assert!(!out.contains(MARK), "{out}");
        (out.lines())
            .filter_map(|line| line.strip_prefix("SET_PRESSURE_ADVANCE ADVANCE="))
            .map(|rest| rest.split(" ;").next().unwrap().parse().unwrap())
            .collect()
    }

    #[test]
    fn a_wall_goes_by_its_highest_speed() {
        // 0.1 mm³/mm at 10, 30 and 20 mm/s: by 3 mm³/s, 0.05 - 0.029. The
        // move after it, the wipe and the wall after are not its own, nor is
        // the speed before it.
        let wall = format!(
            "G1 X0 Y0 F9000\n{}M106 S255\nG1 X1 Y0 E.1 F600\nG1 X2 Y0 E.1 F1800\n\
             G1 X3 Y0 E.1 F1200\nG1 X9 Y9 F9000\nG1 X8 Y9 E.1 F3000\n",
            mark(0.1).line()
        );
        assert_eq!(values(&mut advancer(0.0), &wall), [0.021]);
        // A line that says no speed goes at the last move's: 40 mm/s.
        let inherits = format!("G1 X0 Y0 F2400\n{}G1 X1 Y0 E.1\n", mark(0.1).line());
        assert_eq!(values(&mut advancer(0.0), &inherits), [0.011]);
        // What is slowed on the way goes by its own speed alone.
        let slow = Mark {
            slow: true,
            ..mark(0.1)
        };
        let text = format!(
            "{}G1 X1 Y0 E.1 F600\nG1 X2 Y0 E.1 F1800\n{}G3 X3 Y0 I1 J0 E.1 F1200\n",
            slow.line(),
            mark(0.1).line()
        );
        assert_eq!(values(&mut advancer(0.0), &text), [0.041, 0.031]);
    }

    #[test]
    fn a_value_is_written_where_it_changes_and_after_a_tool_change() {
        let wall = |mark: Mark| format!("{}G1 X1 Y0 E.1 F1800\nG1 X0 Y0 F9000\n", mark.line());
        let mut own = advancer(0.0);
        assert_eq!(values(&mut own, &wall(mark(0.1))), [0.021]);
        // In force still, on the next layer.
        assert!(values(&mut own, &wall(mark(0.1))).is_empty());
        let other = Mark {
            tool: 1,
            ..mark(0.1)
        };
        assert_eq!(values(&mut own, &wall(other)), [0.02]);
        assert_eq!(values(&mut own, &wall(mark(0.1))), [0.021]);
        // Set by something else in between.
        let changed = format!("SET_PRESSURE_ADVANCE ADVANCE=0.3\n{}", wall(mark(0.1)));
        assert_eq!(values(&mut own, &changed), [0.3, 0.021]);
        // Bridges have a value of their own where one is given.
        let bridge = Mark {
            bridge: true,
            ..mark(0.1)
        };
        assert!(values(&mut own, &wall(bridge)).is_empty());
        assert_eq!(values(&mut advancer(0.5), &wall(bridge)), [0.5]);
    }
}
