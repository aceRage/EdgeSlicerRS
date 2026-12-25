//! The slow end of every visit to Bambu's prime tower on a printer whose rack
//! hotends count as extruders (the H3C and P3C; WipeTower.cpp
//! `wipe_tower_tail_slowdown`, a port of Bambu Studio 2.9.1's
//! `apply_wipe_tower_tail_slowdown`): the last few cubic millimetres laid
//! before the head leaves for the part go slower
//! (`prime_tower_tail_slowdown_volume`, `prime_tower_tail_speed_factor`).

use super::writer::{V2, fixed};

/// How much of a visit's end goes slower (mm³, 0 for all of it) and at which
/// share of its speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tail {
    pub volume: f32,
    pub factor: f32,
}

/// A number after `key` on a move's line.
fn word(line: &str, key: char) -> Option<f32> {
    line.split(' ').find_map(|token| {
        let number = token.strip_prefix(key).filter(|rest| !rest.is_empty())?;
        number.parse::<f64>().ok().map(|value| value as f32)
    })
}

/// The line at `feed` mm/min, a whole number.
fn at_feed(line: &str, feed: f32) -> String {
    let own = format!("F{}", ((feed + 0.5).floor() as i32).max(1));
    let mut found = false;
    let words: Vec<&str> = (line.split(' '))
        .map(|token| {
            if !found && token.starts_with('F') {
                found = true;
                own.as_str()
            } else {
                token
            }
        })
        .collect();
    let mut out = words.join(" ");
    if !found {
        out.push(' ');
        out.push_str(&own);
    }
    out
}

/// A straight move of X, Y, E and F alone, which can be cut in two.
fn plain(line: &str) -> bool {
    let mut words = line.split(' ').filter(|token| !token.is_empty());
    words.next() == Some("G1") && words.all(|token| token.starts_with(['X', 'Y', 'E', 'F']))
}

struct Move {
    line: usize,
    e: f32,
    feed: f32,
    /// Where it starts, for a move that can be cut.
    from: Option<V2>,
    to: V2,
}

/// `gcode`, which starts at `start` and after its change of filament goes on
/// from `after_change`, with its end slowed. `area` is the cross-section of
/// the filament that lays it.
pub(crate) fn slowed(gcode: &str, tail: Tail, area: f32, start: V2, after_change: V2) -> String {
    if gcode.is_empty() || area <= 0.0 || tail.factor >= 1.0 - 1e-4 {
        return gcode.to_owned();
    }
    let factor = tail.factor.clamp(0.05, 1.0);
    let mut lines: Vec<String> = gcode.split('\n').map(str::to_owned).collect();
    let mut moves = Vec::new();
    let (mut feed, mut at) = (0.0f32, start);
    for (index, line) in lines.iter().enumerate() {
        if line == "[change_filament_gcode]" {
            at = after_change;
            continue;
        }
        let command = line.split(' ').find(|token| !token.is_empty());
        let arc = matches!(command, Some("G2" | "G3"));
        if command != Some("G1") && !arc {
            continue;
        }
        let (x, y, e, f) = (
            word(line, 'X'),
            word(line, 'Y'),
            word(line, 'E'),
            word(line, 'F'),
        );
        let goes = x.is_some() || y.is_some() || arc;
        // A retraction's own speed is none of the lines'.
        if let Some(f) = f
            && (goes || e.is_none())
        {
            feed = f;
        }
        let from = at;
        at = (x.unwrap_or(at.0), y.unwrap_or(at.1));
        if let Some(e) = e.filter(|e| *e > 0.0)
            && goes
            && feed > 0.0
        {
            moves.push(Move {
                line: index,
                e,
                feed,
                from: (!arc && plain(line)).then_some(from),
                to: at,
            });
        }
    }
    let length = if tail.volume <= 0.0 {
        f32::MAX
    } else {
        tail.volume / area
    };
    let mut slow = 0.0f32;
    for own in moves.iter().rev() {
        if slow >= length - 1e-6 {
            break;
        }
        let left = length - slow;
        slow += own.e;
        let line = &mut lines[own.line];
        let slower = own.feed * factor;
        let Some(from) = own.from.filter(|_| own.e > left + 1e-5) else {
            *line = at_feed(line, slower);
            continue;
        };
        // Only the end of this one: it is cut where that starts.
        let head = 1.0 - left / own.e;
        let place = |p: V2| (fixed(f64::from(p.0), 3), fixed(f64::from(p.1), 3));
        let middle = place((
            from.0 + (own.to.0 - from.0) * head,
            from.1 + (own.to.1 - from.1) * head,
        ));
        if middle == place(own.to) {
            break;
        }
        if middle == place(from) {
            *line = at_feed(line, slower);
            break;
        }
        let e_head = fixed(f64::from(own.e * head), 5);
        let e_tail = own.e - e_head.parse::<f64>().unwrap_or(0.0) as f32;
        let mut cut = format!("G1 X{} Y{} E{e_head}", middle.0, middle.1);
        if let Some(f) = word(line, 'F') {
            cut += &format!(" F{}", fixed(f64::from(f), 3));
        }
        let to = place(own.to);
        let end = format!("G1 X{} Y{} E{}", to.0, to.1, fixed(f64::from(e_tail), 5));
        *line = format!("{cut}\n{}", at_feed(&end, slower));
        break;
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Tail = Tail {
        volume: 3.0,
        factor: 0.5,
    };

    /// Two rows of 2 mm of filament each (1 mm² of it is 1 mm³): the last
    /// 3 mm³ are the second and half of the first, cut in its middle.
    #[test]
    fn the_last_of_a_visit_goes_slower_and_a_row_is_cut_where_that_starts() {
        let rows = "G1 X0 Y0 F9000\nG1 X20 Y0 E2 F4800\n; note\nG1 X20 Y1\nG1 X0 Y1 E2\n\
                    G1 E-1 F1800\n";
        let out = slowed(rows, HALF, 1.0, (0.0, 0.0), (0.0, 0.0));
        assert_eq!(
            out,
            "G1 X0 Y0 F9000\nG1 X10.000 Y0.000 E1.00000 F4800.000\n\
             G1 X20.000 Y0.000 E1.00000 F2400\n; note\nG1 X20 Y1\nG1 X0 Y1 E2 F2400\n\
             G1 E-1 F1800\n"
        );
    }

    /// An arc is not cut: all of it goes slower. A change takes the head to
    /// where its purge starts.
    #[test]
    fn an_arc_is_slowed_whole_and_a_change_moves_the_start() {
        let arc = "G1 X9 Y9 F6000\nG3 X1 Y1 I1 J1 E8\n";
        assert_eq!(
            slowed(arc, HALF, 1.0, (0.0, 0.0), (0.0, 0.0)),
            "G1 X9 Y9 F6000\nG3 X1 Y1 I1 J1 E8 F3000\n"
        );
        let change = "[change_filament_gcode]\nG1 X10 E6 F600\n";
        assert_eq!(
            slowed(change, HALF, 1.0, (4.0, 4.0), (0.0, 5.0)),
            "[change_filament_gcode]\nG1 X5.000 Y5.000 E3.00000 F600.000\n\
             G1 X10.000 Y5.000 E3.00000 F300\n"
        );
    }
}
