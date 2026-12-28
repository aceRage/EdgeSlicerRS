//! The one colour a mixed filament is shown in: its filaments' colours mixed as
//! pigments, each by how many layers it is laid in (MixedFilament.cpp
//! `compute_mixed_filament_display_color`, with split layers and component bias
//! left out as they are in the print).

use super::{Mixed, Row, in_turns, pigment};

/// How many layers of a pattern with a group for each wall are counted.
const LAYERS: usize = 48;

impl Mixed {
    /// The colour of mixed filament `number`, `#RRGGBB`, where the loaded
    /// filaments have `colours` and an object `walls` walls. None where it is
    /// not one.
    pub fn colour(&self, number: usize, colours: &[String], walls: usize) -> Option<String> {
        let row = self.row(number)?;
        if !row.stops.is_empty() {
            // The middle of a gradient of several is no one colour: all alike.
            let each = 100 / row.stops.len();
            let first = 100 - each * (row.stops.len() - 1);
            let parts = (row.stops.iter().enumerate())
                .map(|(at, stop)| (stop.filament, if at == 0 { first } else { each }));
            return blend(parts.collect(), colours);
        }
        let laid = self.laid(row, walls.max(1));
        let mut counts = vec![0; self.loaded + 1];
        for filament in laid {
            if let Some(count) = counts.get_mut(filament) {
                *count += 1;
            }
        }
        blend(counts.into_iter().enumerate().collect(), colours)
    }

    /// The filaments of one round of a row's turns.
    fn laid(&self, row: &Row, walls: usize) -> Vec<usize> {
        let of = |token: &String| row.token(token, self.loaded);
        match row.pattern.as_slice() {
            [] => {}
            [one] => return one.iter().filter_map(of).collect(),
            groups => {
                let round = (groups.iter())
                    .fold(1, |all, group| {
                        let shared = super::common(all as i64, group.len() as i64) as usize;
                        all / shared.max(1) * group.len().max(1)
                    })
                    .min(LAYERS);
                return (0..round)
                    .flat_map(|layer| (0..walls).map(move |wall| (layer, wall)))
                    .filter_map(|(layer, wall)| {
                        let group = &groups[wall.min(groups.len() - 1)];
                        of(group.get(layer % group.len().max(1))?)
                    })
                    .collect();
            }
        }
        if row.takes_several() {
            return in_turns(&row.ids, &row.weights);
        }
        let of_b = row.mix_b.clamp(0, 100);
        let of_a = 100 - of_b;
        let more = (f64::from(of_a.max(of_b)) / f64::from(of_a.min(of_b).max(1))).round() as usize;
        let (a, b) = match (of_a, of_b) {
            (_, 0) => (1, 0),
            (0, _) => (0, 1),
            _ if of_b >= of_a => (1, more.max(1)),
            _ => (more.max(1), 1),
        };
        [vec![row.a; a], vec![row.b; b]].concat()
    }
}

/// Colours mixed by their weights, one after another (`blend_color_multi`).
pub(super) fn blend(parts: Vec<(usize, usize)>, colours: &[String]) -> Option<String> {
    let parts: Vec<([u8; 3], usize)> = (parts.into_iter())
        .filter(|(_, weight)| *weight > 0)
        .filter_map(|(filament, weight)| {
            Some((read(colours.get(filament.checked_sub(1)?)?), weight))
        })
        .collect();
    let [r, g, b] = (!parts.is_empty()).then(|| blended(&parts))?;
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

/// What pigments look like mixed, each with its weight, one after another.
/// Black for none.
pub fn blended(parts: &[([u8; 3], usize)]) -> [u8; 3] {
    let mut parts = parts.iter().filter(|(_, weight)| *weight > 0);
    let Some((mut mixed, mut all)) = parts.next().copied() else {
        return [0; 3];
    };
    for (colour, weight) in parts {
        all += weight;
        mixed = pigment::mix(mixed, *colour, *weight as f32 / all as f32);
    }
    mixed
}

/// Black for what is no colour, as the reference reads it.
fn read(colour: &str) -> [u8; 3] {
    let two = |at: usize| u8::from_str_radix(colour.get(at..at + 2)?, 16).ok();
    match (colour.starts_with('#'), two(1), two(3), two(5)) {
        (true, Some(r), Some(g), Some(b)) => [r, g, b],
        _ => [0; 3],
    }
}
