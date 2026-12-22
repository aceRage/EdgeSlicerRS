//! Templates that turn the fill from layer to layer
//! (`sparse_infill_rotate_template`, `solid_infill_rotate_template`): a
//! list of steps, gone through over and over up the object, each an angle
//! and, where it says so, how far up and along what curve it is reached.
//! Fill.cpp `calculate_infill_rotation_angle`; the language is the one in
//! the reference's doc/print_settings/strength/
//! strength_settings_infill_rotation_template_metalanguage.md:
//!
//! `[±]α[%][*N][joint][-][N|B|T][mm|cm|m|'|"|#|%][!|*]`
//!
//! What the reference does not do as its own description has it is done as
//! described here:
//! - a joint counted in shell layers (`+45/B`) is reached over that many;
//!   there the `B` or `T` is passed over after a joint, and the whole turn
//!   made on one layer;
//! - a turn over a length that is no whole number of layers ends at its
//!   angle; there the last layer is turned past it, and with `$` the arc
//!   sine of more than one is taken, which is no number;
//! - a turn that runs on past the object's top keeps its pace; there it is
//!   a layer short for every such turn (`sdx`), and so a little steeper;
//! - steps that are all taken once or lay nothing (`90!, +30*`) leave the
//!   fill as it is from there on; there the slicer hangs;
//! - a step repeated goes over as many layers, or as far, each time; there
//!   the next time is as long as the last came out, which with a first
//!   layer of another height runs into the layer after;
//! - shell layers are the region's own, not the print's.

/// A template as read.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnTemplate {
    steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    /// In degrees; to add to what the steps before it came to, or, written
    /// without a sign, to begin from.
    angle: f64,
    absolute: bool,
    /// Taken once, and passed over every time after (`!`).
    once: bool,
    /// How many times over it is taken, the angle beginning from the same
    /// place each time; none at all sets the angle and lays no layer (`*`).
    times: u32,
    joint: Option<Joint>,
    /// The curve gone through backwards, from its end to its start.
    backwards: bool,
    reach: Reach,
}

/// How the angle is come to within a step's reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joint {
    Linear,
    /// A sine, steep at the middle or at the ends, in full or by half.
    SteepMiddle(bool),
    SteepEnds(bool),
    ArcSine,
    /// A quarter of a circle, fast first or slow first.
    QuarterFast,
    QuarterSlow,
    /// A power of what is left, taken from one or as it is.
    Power(i32, bool),
    /// Anywhere within the turn, layer by layer.
    Random,
    /// Anywhere within half a turn either way of the line.
    Scattered,
    Middle,
    End,
}

/// How far up a step goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    One,
    Layers(f64),
    BottomShell,
    TopShell,
    Length(f64),
    /// Layers of the object's own layer height.
    Standard(f64),
    /// A share of the object's height.
    OfHeight(f64),
}

/// The object a template turns the fill of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnedObject<'a> {
    /// Where each of its layers starts and ends above its foot, in mm.
    pub layers: &'a [(f64, f64)],
    /// The object's layer height, and how high it stands, in mm.
    pub layer_height: f64,
    pub height: f64,
    /// The shell layers `B` and `T` stand for.
    pub bottom_shell_layers: usize,
    pub top_shell_layers: usize,
}

impl TurnedObject<'_> {
    /// How far up `step` goes, in mm, where it says so in mm.
    fn length(&self, step: &Step) -> Option<f64> {
        match step.reach {
            Reach::Length(length) => Some(length),
            Reach::Standard(count) => Some(count * self.layer_height),
            Reach::OfHeight(share) => Some(share * self.height),
            _ => None,
        }
    }

    /// Over how many layers `step` goes, where it says so in layers.
    fn count(&self, step: &Step) -> Option<f64> {
        match step.reach {
            Reach::Layers(count) => Some(count),
            Reach::BottomShell => Some(self.bottom_shell_layers as f64),
            Reach::TopShell => Some(self.top_shell_layers as f64),
            _ => None,
        }
        .filter(|count| *count > 0.0)
    }

    /// The top of the last layer of those `step` goes over, begun on layer
    /// `index`: past the object's top, as if it went on.
    fn after(&self, step: &Step, index: usize) -> f64 {
        let more = (self.count(step).unwrap_or(1.0) - 1.0).max(0.0) as usize;
        let last = self.layers.len() - 1;
        let end = index + more;
        self.layers[end.min(last)].1 + end.saturating_sub(last) as f64 * self.layer_height
    }
}

/// The number `text` starts with, if it does, and what follows it.
fn number(text: &str, signed: bool) -> (Option<f64>, &str) {
    let sign = usize::from(signed && text.starts_with(['+', '-']));
    let end = (text[sign..])
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map_or(text.len(), |at| sign + at);
    match text[..end].parse() {
        Ok(number) => (Some(number), &text[end..]),
        Err(_) => (None, text),
    }
}

/// Takes `mark` off the front of `text`, and says whether it was there.
fn take(text: &mut &str, mark: char) -> bool {
    match text.strip_prefix(mark) {
        Some(rest) => {
            *text = rest;
            true
        }
        None => false,
    }
}

/// How many times over, past a `*`: none at all where no number stands
/// there.
fn times(text: &mut &str) -> Option<u32> {
    take(text, '*').then(|| {
        let (count, rest) = number(text, false);
        *text = rest;
        count.map_or(0, |count| count as u32)
    })
}

impl Step {
    /// Reads one, with what of it could not be read.
    fn read(text: &str) -> (Self, String) {
        let once = text.contains('!');
        let text: String = text.chars().filter(|c| *c != '!').collect();
        let mut rest = text.as_str();
        let absolute = rest.starts_with(|c: char| c.is_ascii_digit());
        let (angle, after) = number(rest, true);
        let mut angle = angle.unwrap_or(0.0);
        rest = after;
        if take(&mut rest, '%') {
            angle *= 3.6;
        }
        let first = times(&mut rest);
        let joint = rest.chars().next().and_then(|sign| {
            Some(match sign {
                '/' => Joint::Linear,
                'N' => Joint::SteepMiddle(true),
                'n' => Joint::SteepMiddle(false),
                'Z' => Joint::SteepEnds(true),
                'z' => Joint::SteepEnds(false),
                '$' => Joint::ArcSine,
                'L' => Joint::QuarterFast,
                'l' => Joint::QuarterSlow,
                'U' => Joint::Power(2, true),
                'u' => Joint::Power(2, false),
                'Q' => Joint::Power(3, true),
                'q' => Joint::Power(3, false),
                '~' => Joint::Random,
                '^' => Joint::Scattered,
                '|' => Joint::Middle,
                '#' => Joint::End,
                _ => return None,
            })
        });
        if joint.is_some() {
            rest = &rest[1..];
        }
        let backwards = take(&mut rest, '-');
        if !backwards {
            take(&mut rest, '+');
        }
        let (count, after) = number(rest, false);
        rest = after;
        let reach = match count {
            // Nothing at all is a layer.
            None | Some(0.0) if take(&mut rest, 'B') => Reach::BottomShell,
            None | Some(0.0) if take(&mut rest, 'T') => Reach::TopShell,
            None | Some(0.0) => Reach::One,
            Some(count) => {
                if take(&mut rest, '%') {
                    Reach::OfHeight(count / 100.0)
                } else if take(&mut rest, '#') {
                    Reach::Standard(count)
                } else if take(&mut rest, '\'') {
                    Reach::Length(count * 12.0 * 25.4)
                } else if take(&mut rest, '"') {
                    Reach::Length(count * 25.4)
                } else if take(&mut rest, 'c') {
                    take(&mut rest, 'm');
                    Reach::Length(count * 10.0)
                } else if take(&mut rest, 'm') {
                    let mm = take(&mut rest, 'm');
                    Reach::Length(count * if mm { 1.0 } else { 1000.0 })
                } else {
                    Reach::Layers(count)
                }
            }
        };
        let last = times(&mut rest);
        (
            Self {
                angle,
                absolute,
                once,
                times: first.or(last).unwrap_or(1),
                joint,
                backwards,
                reach,
            },
            rest.to_owned(),
        )
    }
}

impl TurnTemplate {
    /// Reads a template: none where nothing is set. What of it says
    /// nothing in the language comes with it; the reference passes over
    /// it as well.
    pub fn read(text: &str) -> Option<(Self, Vec<String>)> {
        let mut unread = Vec::new();
        let steps: Vec<Step> = text
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|step| !step.is_empty())
            .map(|step| {
                let (step, rest) = Step::read(step);
                if !rest.is_empty() {
                    unread.push(rest);
                }
                step
            })
            .collect();
        (!steps.is_empty()).then_some((Self { steps }, unread))
    }

    /// Whether the turns depend on how high the object is.
    pub fn goes_by_height(&self) -> bool {
        (self.steps.iter()).any(|step| matches!(step.reach, Reach::OfHeight(_)))
    }

    /// The direction of the fill on each of the object's layers, in
    /// radians counter-clockwise from +x.
    pub fn directions(&self, object: &TurnedObject<'_>) -> Vec<f64> {
        let steps = &self.steps;
        let mut done = vec![false; steps.len()];
        let mut at = 0;
        // What is being laid: from where, by how much more, how.
        let (mut start, mut turn) = (0.0, 0.0);
        let mut joint = None;
        let mut backwards = false;
        let mut again = 0u32;
        let mut laying: Option<&Step> = None;
        let (mut from, mut to) = (0.0, f64::NEG_INFINITY);
        let mut found = Vec::with_capacity(object.layers.len());
        for (index, &(bottom, top)) in object.layers.iter().enumerate() {
            // A step holds as far as the layers whose middles lie in it.
            if to + 1e-9 < 0.5 * (bottom + top) {
                if again > 0 {
                    to = match laying.and_then(|step| object.length(step)) {
                        Some(length) => to + length,
                        None => laying.map_or(top, |step| object.after(step, index)),
                    };
                    from = bottom;
                    again -= 1;
                } else {
                    from = bottom;
                    to = top;
                    joint = None;
                    // Whether the last one taken laid nothing.
                    let mut idle = false;
                    for tried in 1.. {
                        if !done[at] {
                            let step = &steps[at];
                            done[at] = step.once;
                            start += turn;
                            turn = step.angle;
                            backwards = false;
                            idle = step.times == 0;
                            if !idle {
                                joint = step.joint;
                                backwards = step.backwards;
                                again = step.times - 1;
                                laying = Some(step);
                                // Without a joint the angle is each
                                // layer's.
                                if let Some(layers) = object.count(step)
                                    && joint.is_none()
                                    && !step.absolute
                                {
                                    turn *= layers.trunc();
                                }
                                to = match object.length(step) {
                                    Some(length) => bottom + length,
                                    None => object.after(step, index),
                                };
                            }
                            if step.absolute {
                                start = step.angle;
                                turn = 0.0;
                            }
                        }
                        at = (at + 1) % steps.len();
                        if done.iter().all(|done| *done)
                            || !((at > 0 && idle) || done[at])
                            // Round once and nothing laid.
                            || (idle && tried >= steps.len())
                        {
                            break;
                        }
                    }
                }
            }
            let part = if backwards { to - top } else { top - from } / (to - from);
            let part = curve(joint, part.clamp(0.0, 1.0), backwards, index as u64);
            found.push((start + turn * part).rem_euclid(360.0).to_radians());
        }
        found
    }
}

/// How much of a turn is made `part` of the way through it.
fn curve(joint: Option<Joint>, part: f64, backwards: bool, layer: u64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    let wave = |whole: bool| (part * TAU).sin() / if whole { TAU } else { 2.0 * TAU };
    match joint {
        None | Some(Joint::Linear) => part,
        Some(Joint::SteepMiddle(whole)) => part - wave(whole),
        Some(Joint::SteepEnds(whole)) => part + wave(whole),
        Some(Joint::ArcSine) => (part * 2.0 - 1.0).asin() / PI + 0.5,
        Some(Joint::QuarterFast) => (part * FRAC_PI_2).sin(),
        Some(Joint::QuarterSlow) => 1.0 - (part * FRAC_PI_2).cos(),
        Some(Joint::Power(power, true)) => 1.0 - (1.0 - part).powi(power),
        Some(Joint::Power(power, false)) => (1.0 - part).powi(power),
        Some(Joint::Random) => random(layer),
        Some(Joint::Scattered) => part + random(layer) - 0.5,
        Some(Joint::Middle) => 0.5,
        Some(Joint::End) => {
            if backwards {
                0.0
            } else {
                1.0
            }
        }
    }
}

/// The first number of a 64-bit Mersenne twister (`std::mt19937_64`) begun
/// from `seed`, from 0 to 1: the reference begins one from each layer's
/// place in the object, so that a layer has one angle whoever asks.
fn random(seed: u64) -> f64 {
    let mut state = [0u64; 157];
    state[0] = seed;
    for at in 1..state.len() {
        let last = state[at - 1];
        state[at] = 6_364_136_223_846_793_005u64
            .wrapping_mul(last ^ (last >> 62))
            .wrapping_add(at as u64);
    }
    let joined = (state[0] & 0xffff_ffff_8000_0000) | (state[1] & 0x7fff_ffff);
    let mut drawn = state[156] ^ (joined >> 1);
    if joined & 1 == 1 {
        drawn ^= 0xb502_6f5a_a966_19e9;
    }
    drawn ^= (drawn >> 29) & 0x5555_5555_5555_5555;
    drawn ^= (drawn << 17) & 0x71d6_7fff_eda6_0000;
    drawn ^= (drawn << 37) & 0xfff7_eee0_0000_0000;
    drawn ^= drawn >> 43;
    drawn as f64 / u64::MAX as f64
}

/// Which way a region's fill runs on each layer, in radians, where a
/// template says; None where nothing turns it but the usual quarter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turns {
    pub sparse: Option<Vec<f64>>,
    pub solid: Option<Vec<f64>>,
}

impl Turns {
    /// Turns what a layer's fill is laid by. A direction from a template
    /// is every layer's own, and is not turned from layer to layer on top
    /// of that (`is_using_template_angle`).
    pub fn turn(&self, params: &mut crate::FillParams, layer: usize) {
        if let Some(sparse) = &self.sparse {
            params.sparse_angle = sparse[layer];
            params.sparse_alternate = false;
        }
        if let Some(solid) = &self.solid {
            params.solid_angle = solid[layer];
            params.solid_alternate = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The direction on each of `count` layers 0.2 mm high, in degrees.
    fn degrees(template: &str, count: usize) -> Vec<f64> {
        let layers: Vec<(f64, f64)> = (0..count)
            .map(|layer| (0.2 * layer as f64, 0.2 * (layer + 1) as f64))
            .collect();
        let object = TurnedObject {
            layers: &layers,
            layer_height: 0.2,
            height: 0.2 * count as f64,
            bottom_shell_layers: 3,
            top_shell_layers: 5,
        };
        let (template, unread) = TurnTemplate::read(template).unwrap();
        assert!(unread.is_empty(), "{unread:?}");
        (template.directions(&object).iter())
            .map(|angle| (angle.to_degrees() * 1e4).round() / 1e4)
            .collect()
    }

    /// The sequences the reference's own description gives.
    #[test]
    fn templates_say_what_their_description_says() {
        for (template, all) in [
            ("0", vec![0.0, 0.0, 0.0]),
            ("0, 90", vec![0.0, 90.0, 0.0, 90.0]),
            ("0,15 30", vec![0.0, 15.0, 30.0, 0.0]),
            ("25%", vec![90.0, 90.0]),
            ("+30", vec![30.0, 60.0, 90.0, 120.0]),
            ("-30", vec![330.0, 300.0, 270.0]),
            ("+15%", vec![54.0, 108.0, 162.0]),
            ("0, +30, +90", vec![0.0, 30.0, 120.0, 0.0]),
            ("5, 10, +20", vec![5.0, 10.0, 30.0, 5.0, 10.0]),
            ("5, 10*, +20", vec![5.0, 30.0, 5.0, 30.0]),
            ("5, 10!, +20", vec![5.0, 10.0, 30.0, 5.0, 25.0, 5.0, 25.0]),
            ("5, 10*!, +20", vec![5.0, 30.0, 5.0, 25.0, 5.0, 25.0]),
            ("5, 10*3, +20", vec![5.0, 10.0, 10.0, 10.0, 30.0, 5.0]),
            ("B!, +30", vec![0.0, 0.0, 0.0, 30.0, 60.0, 90.0]),
            ("+15#3", vec![15.0, 15.0, 15.0, 30.0, 30.0, 30.0, 45.0]),
            ("+15#-3", vec![0.0, 0.0, 0.0, 15.0, 15.0, 15.0, 30.0]),
            ("+30/3#", vec![10.0, 20.0, 30.0, 40.0]),
            ("+30/-3#", vec![20.0, 10.0, 0.0, 50.0]),
        ] {
            assert_eq!(degrees(template, all.len()), all, "{template}");
        }
        // The same turn by layers and by height, twice over at half.
        let whole = degrees("+45/100", 100);
        assert_eq!(whole, degrees("+45/100%", 100));
        assert_eq!((whole[49], whole[99]), (22.5, 45.0));
        assert_eq!(degrees("+45/50%", 100)[99], 90.0);
        assert_eq!(degrees("-50%Z1cm", 100)[49], 180.0);
    }

    /// As worked out by the reference's own code.
    #[test]
    fn curves_and_chance_are_the_references() {
        for (template, layers) in [
            ("+90N5", [27.5806, 62.4194, 85.6229, 90.0000]),
            ("+90n5", [31.7903, 58.2097, 78.8114, 90.0000]),
            ("+90Z5", [44.4194, 45.5806, 58.3771, 90.0000]),
            ("+90z5", [40.2097, 49.7903, 65.1886, 90.0000]),
            ("+90$5", [39.2315, 50.7685, 63.4349, 90.0000]),
            ("+90L5", [52.9007, 72.8115, 85.5951, 90.0000]),
            ("+90l5", [17.1885, 37.0993, 62.1885, 90.0000]),
            ("+90U5", [57.6000, 75.6000, 86.4000, 90.0000]),
            ("+90u5", [32.4000, 14.4000, 3.6000, 0.0000]),
            ("+90Q5", [70.5600, 84.2400, 89.2800, 90.0000]),
            ("+90q5", [19.4400, 5.7600, 0.7200, 0.0000]),
            ("+90|5", [45.0000, 45.0000, 45.0000, 45.0000]),
            ("+90~5", [12.0489, 81.3244, 50.2889, 70.6993]),
            ("+90^5", [3.0489, 90.3244, 77.2889, 115.6993]),
        ] {
            assert_eq!(degrees(template, 5)[1..], layers, "{template}");
        }
    }

    #[test]
    fn what_the_reference_gets_wrong_is_done_as_described() {
        // Counted in shell layers after a joint.
        assert_eq!(degrees("+30/B", 4), [10.0, 20.0, 30.0, 40.0]);
        // No further than asked, and never by an arc sine of more than one.
        assert_eq!(degrees("+90$0.45mm", 2)[1], 70.5288);
        assert_eq!(degrees("+90$0.35mm", 2)[1], 90.0);
        assert_eq!(degrees("+90/0.35mm", 2)[1], 90.0);
        // On past the top at the same pace.
        assert_eq!(degrees("+90/90", 10), degrees("+90/90", 90)[..10]);
        // Nothing left to lay: the reference never comes back from these.
        assert_eq!(degrees("90!, +30*", 3)[0], 90.0);
        assert_eq!(degrees("+30*", 3).len(), 3);
    }

    #[test]
    fn a_repeated_step_goes_over_as_many_layers_each_time() {
        // With a first layer half as high again.
        let layers = [(0.0, 0.3), (0.3, 0.5), (0.5, 0.7), (0.7, 0.9)];
        let object = TurnedObject {
            layers: &layers,
            layer_height: 0.2,
            height: 0.9,
            bottom_shell_layers: 3,
            top_shell_layers: 5,
        };
        let (template, _) = TurnTemplate::read("90*2, 0").unwrap();
        let found: Vec<f64> = (template.directions(&object).iter())
            .map(|angle| angle.to_degrees().round())
            .collect();
        assert_eq!(found, [90.0, 90.0, 0.0, 90.0]);
    }

    #[test]
    fn what_means_nothing_is_said() {
        assert!(TurnTemplate::read(" ").is_none());
        assert!(TurnTemplate::read("").is_none());
        let (read, unread) = TurnTemplate::read("+30S5, 45").unwrap();
        assert_eq!(unread, ["S5"]);
        assert_eq!(read.steps.len(), 2);
        let by_height = |text: &str| TurnTemplate::read(text).unwrap().0.goes_by_height();
        assert!(by_height("0,+30/50%"));
        assert!(!by_height("25%,+30/5mm"));
    }
}
