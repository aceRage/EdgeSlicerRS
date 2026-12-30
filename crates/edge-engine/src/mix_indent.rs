//! `mixed_filament_surface_indentation`: what is painted in a mixed filament
//! is drawn in above 0, and spread out below it (PrintObjectSlice.cpp
//! `apply_mixed_surface_indentation`). A strip as wide along the outline of all
//! that is painted on the layer goes back to what it was painted over, along
//! the object's surface as well; spread out, a mix takes from what is not
//! painted, never from what is painted in a loaded filament, nor from a mix of
//! a lower number.
//!
//! Before the patches are given to the filaments of each layer, so a mix has
//! the same place on all its layers. A part in a mixed filament that is not
//! painted keeps its size, as in the reference.
//!
//! What the reference means to do. As it is there, the paint has a place of its
//! own for what is not painted, which `apply_mixed_surface_indentation` does
//! not count with: it takes each filament for the one after it, so that a mix
//! stays as it is and paint of the last loaded filament is drawn in instead.

use edge_clip::{ClipError, Join};
use edge_config::mixed::Mixed;
use edge_config::{ConfigError, Settings};
use edge_geom::{Coord, ExPolygon, scaled};
use edge_paint::Share;

/// What the reference grows an area by before it is taken from another.
const HAIR: Coord = 1_000;

/// How far the mixes are drawn in, or spread out below 0, where they are.
pub(crate) fn asked(settings: &Settings) -> Result<Option<Coord>, ConfigError> {
    let by = settings.float("mixed_filament_surface_indentation")?;
    Ok(by
        .map(|by| scaled(by.clamp(-2.0, 2.0)))
        .filter(|by| *by != 0))
}

/// Draws the mixes of an object in by `by`, each layer's `shares` within its
/// `outlines`.
pub(crate) fn apply(
    mixed: &Mixed,
    by: Coord,
    outlines: &[&[ExPolygon]],
    layers: &mut [Vec<Share>],
) -> Result<(), ClipError> {
    let is_mix = |colour: u8| mixed.row(usize::from(colour)).is_some();
    for (shares, outline) in layers.iter_mut().zip(outlines) {
        if !shares.iter().any(|(colour, _)| is_mix(*colour)) {
            continue;
        }
        let of = |own: &dyn Fn(u8) -> bool| -> Vec<ExPolygon> {
            (shares.iter().filter(|(colour, _)| own(*colour)))
                .flat_map(|(_, area)| area.iter().cloned())
                .collect()
        };
        if by > 0 {
            let painted = edge_clip::union_ex(&of(&|_| true))?;
            let within = edge_clip::offset(&painted, -by, Join::MITER)?;
            for (_, area) in shares.iter_mut().filter(|(colour, _)| is_mix(*colour)) {
                *area = edge_clip::intersection(area, &within)?;
            }
        } else {
            let mut taken = of(&|colour| !is_mix(colour));
            let mut mixes: Vec<usize> = (0..shares.len())
                .filter(|at| is_mix(shares[*at].0))
                .collect();
            mixes.sort_by_key(|at| shares[*at].0);
            for at in mixes {
                let area = &mut shares[at].1;
                let wide = edge_clip::offset(area, -by, Join::MITER)?;
                let mut wide = edge_clip::intersection(&wide, outline)?;
                if !taken.is_empty() {
                    let taken = edge_clip::offset(&taken, HAIR, Join::MITER)?;
                    wide = edge_clip::difference(&wide, &taken)?;
                }
                taken.extend(wide.iter().cloned());
                *area = wide;
            }
        }
        shares.retain(|(_, area)| !area.is_empty());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon};

    fn block(from: [f64; 2], to: [f64; 2]) -> Vec<ExPolygon> {
        let corners = [from, [to[0], from[1]], to, [from[0], to[1]]];
        vec![ExPolygon {
            contour: Polygon {
                points: corners.map(|[x, y]| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }]
    }

    /// The box round each share, in hundredths of a millimetre.
    fn laid(by: f64, shares: &[(u8, [[f64; 2]; 2])]) -> Vec<(u8, [i64; 4])> {
        let mixed = Mixed::parse("1,2,1,1,50,0;2,3,1,1,50,0", 3);
        let outline = block([0.0, 0.0], [20.0, 20.0]);
        let mut layers = vec![
            (shares.iter())
                .map(|(colour, [from, to])| (*colour, block(*from, *to)))
                .collect(),
        ];
        apply(&mixed, scaled(by), &[&outline], &mut layers).unwrap();
        (layers[0].iter())
            .map(|(colour, area)| {
                let points = || area.iter().flat_map(|area| &area.contour.points);
                let round = |at: Coord| (edge_geom::unscaled(at) * 100.0).round() as i64;
                let reach = [
                    round(points().map(|at| at.x).min().unwrap()),
                    round(points().map(|at| at.y).min().unwrap()),
                    round(points().map(|at| at.x).max().unwrap()),
                    round(points().map(|at| at.y).max().unwrap()),
                ];
                (*colour, reach)
            })
            .collect()
    }

    /// Along the object's surface and what is not painted, not along a colour.
    #[test]
    fn a_mix_is_drawn_in_from_the_outline_of_the_paint() {
        let (mix, colour) = ([[0.0, 0.0], [10.0, 5.0]], [[10.0, 0.0], [20.0, 5.0]]);
        assert_eq!(
            laid(0.5, &[(4, mix), (2, colour)]),
            [(4, [50, 50, 1000, 450]), (2, [1000, 0, 2000, 500])]
        );
        // One too narrow for it is gone.
        assert_eq!(laid(0.5, &[(4, [[0.0, 0.0], [10.0, 0.9]])]), []);
    }

    #[test]
    fn a_mix_is_spread_over_what_is_not_painted() {
        let (first, second) = ([[0.0, 0.0], [10.0, 5.0]], [[10.0, 0.0], [15.0, 5.0]]);
        // The one of the lower number first, whatever order they come in.
        assert_eq!(
            laid(-1.0, &[(5, second), (4, first)]),
            [(5, [1100, 0, 1600, 600]), (4, [0, 0, 1100, 600])]
        );
        assert_eq!(
            laid(-1.0, &[(4, first), (2, second)]),
            [(4, [0, 0, 1100, 600]), (2, [1000, 0, 1500, 500])]
        );
    }
}
