//! A skirt on a plate printed from nozzles of two sizes: which filament
//! lays it on each of its layers, and in what lines.
//!
//! The reference cuts every skirt once, for the first object's support
//! filament or filament 1 (Print.cpp `skirt_flow`), and whichever filament
//! comes to it lays those lines, on each layer another one (GCode.cpp
//! `generate_skirt`, `skirt_loops_per_extruder_all_printing`): 0.5 mm wide
//! from a 0.8 mm nozzle, 0.82 mm wide from a 0.4. Here a skirt is laid from
//! the finest nozzle all the way up wherever that one prints beside it, and
//! by another only where it does not, each in lines as wide as its own
//! nozzle lays, on the strip the first layer's lines cover.

use edge_adhesion::AdhesionSettings;

use crate::Failure;

/// A layer a skirt may stand on: the filaments that print what it goes
/// round there, from 1 and in their order, and how far the layer's top is
/// over the bed.
pub(crate) struct Beside {
    pub(crate) filaments: Vec<usize>,
    pub(crate) top: f64,
}

/// What a nozzle is asked for a skirt.
pub(crate) struct Nozzles<'a> {
    /// The diameter a filament prints from.
    pub(crate) size: &'a dyn Fn(usize) -> f64,
    /// The highest layer a filament's nozzle lays.
    pub(crate) highest: &'a dyn Fn(usize) -> f64,
}

/// The filament that lays a skirt on each of `layers`, `None` where nothing
/// it goes round is printed; `Err` names the first layer, from 0, that no
/// nozzle there can lay the skirt on, and how high it would be.
///
/// One layer of skirt is the first turn's. One that goes on above is the
/// finest nozzle's, as only that one prints on every layer beside slabs; a
/// layer it does not print on is the finest's of those that do and whose
/// nozzle lays as much as there is over the skirt so far.
pub(crate) fn laid_by(
    layers: &[Beside],
    nozzles: &Nozzles<'_>,
) -> Result<Vec<Option<usize>>, (usize, f64)> {
    let finest = |filaments: &mut dyn Iterator<Item = usize>| {
        filaments.min_by(|a, b| (nozzles.size)(*a).total_cmp(&(nozzles.size)(*b)))
    };
    let count = (layers.iter())
        .filter(|layer| !layer.filaments.is_empty())
        .count();
    let mut chosen = None;
    let mut below = None;
    (layers.iter().enumerate())
        .map(|(at, layer)| {
            let Some(first) = layer.filaments.first().copied() else {
                return Ok(None);
            };
            let Some((main, top)) = chosen.zip(below) else {
                let by = match count {
                    1 => first,
                    _ => finest(&mut layer.filaments.iter().copied()).unwrap_or(first),
                };
                (chosen, below) = (Some(by), Some(layer.top));
                return Ok(Some(by));
            };
            let rise = layer.top - top;
            let lays = |filament: &usize| (nozzles.highest)(*filament) + 1e-6 >= rise;
            let alike =
                |filament: &usize| ((nozzles.size)(*filament) - (nozzles.size)(main)).abs() < 1e-6;
            let by = (layer.filaments.iter().copied())
                .find(|filament| alike(filament) && lays(filament))
                .or_else(|| finest(&mut layer.filaments.iter().copied().filter(lays)))
                .ok_or((at, rise))?;
            below = Some(layer.top);
            Ok(Some(by))
        })
        .collect()
}

/// How `like` lays a skirt over one of `loops` loops of `first`'s, on a
/// layer above the first (`height` is the first layer's, whose lines it is
/// laid out for): as many of its own lines as fill the same strip, at least
/// one, in its middle, but no nearer than halfway to what the skirt goes
/// round.
pub(crate) fn over(
    first: &AdhesionSettings,
    loops: usize,
    like: &AdhesionSettings,
    height: f64,
) -> Result<AdhesionSettings, Failure> {
    let from = first.skirt_flow(height)?.spacing;
    let own = like.skirt_flow(height)?.spacing;
    // Of a skirt that goes on as one loop, the innermost.
    let (strip, count) = match first.single_loop_above_first {
        true => (from, 1),
        false => {
            let strip = loops as f64 * from;
            (strip, ((strip / own).round() as usize).max(1))
        }
    };
    let start = first.skirt_distance + (strip - count as f64 * own) / 2.0;
    Ok(AdhesionSettings {
        skirt_loops: count,
        skirt_distance: start.max(first.skirt_distance / 2.0),
        min_skirt_length: 0.0,
        skirt_start_angle: first.skirt_start_angle,
        ..like.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers(of: &[(&[usize], f64)]) -> Vec<Beside> {
        (of.iter())
            .map(|(filaments, top)| Beside {
                filaments: filaments.to_vec(),
                top: *top,
            })
            .collect()
    }

    /// Filament 1 on a 0.8 mm nozzle, 2 on a 0.4, 3 on another 0.8.
    fn by(of: &[(&[usize], f64)]) -> Result<Vec<Option<usize>>, (usize, f64)> {
        let size = |filament: usize| [0.8, 0.4, 0.8][filament - 1];
        let highest = |filament: usize| [0.56, 0.28, 0.56][filament - 1];
        laid_by(
            &layers(of),
            &Nozzles {
                size: &size,
                highest: &highest,
            },
        )
    }

    #[test]
    fn a_skirt_goes_up_from_the_finest_nozzle() {
        // One layer: whoever prints first there.
        assert_eq!(by(&[(&[1, 2], 0.25)]), Ok(vec![Some(1)]));
        // More: the finer nozzle on all of them.
        assert_eq!(
            by(&[(&[1, 2], 0.25), (&[2], 0.45), (&[2, 1], 0.65)]),
            Ok(vec![Some(2); 3])
        );
    }

    /// Above the finer nozzle's part the larger lays the skirt, in its
    /// slabs; where only the larger prints at first, the skirt is its own.
    #[test]
    fn another_nozzle_lays_what_the_finest_does_not_come_to() {
        assert_eq!(
            by(&[(&[1, 2], 0.25), (&[2], 0.45), (&[3, 1], 0.85), (&[], 1.25)]),
            Ok(vec![Some(2), Some(2), Some(3), None])
        );
        assert_eq!(
            by(&[(&[1], 0.25), (&[2, 1], 0.65), (&[2], 0.85)]),
            Ok(vec![Some(1), Some(1), Some(2)])
        );
    }

    /// 0.4 mm over the skirt so far is more than a 0.4 mm nozzle lays: the
    /// larger does where it prints, and else the layer is named.
    #[test]
    fn no_nozzle_lays_the_skirt_higher_than_it_can() {
        assert_eq!(
            by(&[(&[2, 1], 0.25), (&[2, 1], 0.65)]),
            Ok(vec![Some(2), Some(1)])
        );
        let (at, rise) = by(&[(&[2, 1], 0.25), (&[2], 0.65)]).unwrap_err();
        assert_eq!(at, 1);
        assert!((rise - 0.4).abs() < 1e-9);
    }

    /// Lines of 0.5 mm, 0.25 high, stand 0.44635 mm apart, those of 0.82
    /// mm 0.76635: two of the first are as good as one of the second, laid
    /// in the middle of their strip, and one of the second as two.
    #[test]
    fn the_strip_of_the_first_layer_is_filled() {
        let settings = |width: f64, nozzle: f64| AdhesionSettings {
            initial_layer_line_width: edge_config::FloatOrPercent::Value(width),
            nozzle_diameter: nozzle,
            skirt_distance: 3.0,
            ..AdhesionSettings::default()
        };
        let (fine, wide) = (settings(0.5, 0.4), settings(0.82, 0.8));
        let own = over(&fine, 2, &wide, 0.25).unwrap();
        assert_eq!(own.skirt_loops, 1);
        assert!((own.skirt_distance - 3.0632).abs() < 1e-3, "{own:?}");
        // One loop: 0.16 mm out over it on either side, but never nearer
        // than half the gap.
        let own = over(&fine, 1, &wide, 0.25).unwrap();
        assert!((own.skirt_distance - 2.84).abs() < 1e-3, "{own:?}");
        let near = AdhesionSettings {
            skirt_distance: 0.0,
            ..fine.clone()
        };
        assert_eq!(over(&near, 1, &wide, 0.25).unwrap().skirt_distance, 0.0);
        let own = over(&wide, 1, &fine, 0.25).unwrap();
        assert_eq!(own.skirt_loops, 2);
        assert!((own.skirt_distance - 2.93682).abs() < 1e-3, "{own:?}");
        // As one loop above the first layer, over the innermost.
        let single = AdhesionSettings {
            single_loop_above_first: true,
            ..fine
        };
        let own = over(&single, 3, &wide, 0.25).unwrap();
        assert_eq!(own.skirt_loops, 1);
        assert!((own.skirt_distance - 2.84).abs() < 1e-3, "{own:?}");
    }
}
