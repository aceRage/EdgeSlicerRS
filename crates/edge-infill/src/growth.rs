//! Top and bottom surfaces grown over what lies beside them
//! (`top_surface_expansion`, `bottom_surface_expansion`): top fill runs on
//! under what rises from the middle of a top surface, and a bottom or a
//! bridge over the parts it rests on (PrintObject.cpp
//! `detect_surfaces_type`, `expand_surfaces_by_island`).

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Polygon};

/// Which way a surface is grown (`top_surface_expansion_direction`,
/// `bottom_surface_expansion_direction`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrowthDirection {
    #[default]
    Both,
    /// Only into its holes.
    Inward,
    /// Only past its outer edge.
    Outward,
}

/// How surfaces of one kind are grown, in scaled units. The widths go by
/// the print's layer height on every layer but the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    pub distance: Coord,
    pub direction: GrowthDirection,
    /// How far what is grown stays clear of the walls.
    pub margin: Coord,
    /// The ground the walls take, on the first layer and on the others:
    /// that of the one wall a surface keeps where it keeps only one.
    pub walls: [Coord; 2],
    /// A surface nowhere wider than twice this is left as it is; again
    /// for the first layer and the others.
    pub least: [Coord; 2],
}

fn first(first_layer: bool, of: [Coord; 2]) -> Coord {
    of[usize::from(!first_layer)]
}

impl Growth {
    /// The top faces of a layer, grown, less its bottom ones: "this can
    /// only add area".
    pub(crate) fn top(
        &self,
        top: &[ExPolygon],
        slices: &[ExPolygon],
        bottom: &[ExPolygon],
        first_layer: bool,
    ) -> Result<Vec<ExPolygon>, ClipError> {
        let mut grown = self.grown(top, slices, first_layer)?;
        if grown.is_empty() {
            return Ok(top.to_vec());
        }
        grown.extend(top.iter().cloned());
        edge_clip::difference(&edge_clip::union_ex(&grown)?, bottom)
    }

    /// What the pieces of a layer's bottom faces are grown over beyond
    /// what is `claimed`. A piece no wider than about two lines, as an
    /// overhanging slope leaves on every layer, is not grown.
    pub(crate) fn bottom(
        &self,
        bottom: &[ExPolygon],
        slices: &[ExPolygon],
        claimed: &[ExPolygon],
    ) -> Result<Vec<ExPolygon>, ClipError> {
        let mut seeds = Vec::new();
        for piece in bottom {
            let wide = edge_clip::opening(std::slice::from_ref(piece), self.least[1], Join::MITER)?;
            if !wide.is_empty() {
                seeds.push(piece.clone());
            }
        }
        if seeds.is_empty() {
            return Ok(seeds);
        }
        let grown = self.grown(&edge_clip::union_ex(&seeds)?, slices, false)?;
        edge_clip::difference(&grown, claimed)
    }

    /// Each island is grown in by itself, inside its walls: "growing one
    /// island's surface across a gap into another is never allowed".
    fn grown(
        &self,
        surface: &[ExPolygon],
        slices: &[ExPolygon],
        first_layer: bool,
    ) -> Result<Vec<ExPolygon>, ClipError> {
        let mut all = Vec::new();
        let walls = first(first_layer, self.walls);
        for island in edge_clip::union_ex(slices)? {
            let island = [island];
            let inside = if walls > 0 {
                edge_clip::offset(&island, -walls, Join::MITER)?
            } else {
                island.to_vec()
            };
            let here = edge_clip::intersection_near(&inside, surface, 100)?;
            let least = first(first_layer, self.least);
            if here.is_empty() || edge_clip::opening(&here, least, Join::MITER)?.is_empty() {
                continue;
            }
            let mut grown = edge_clip::offset(&here, self.distance, Join::Miter { limit: 2.0 })?;
            if self.direction != GrowthDirection::Both {
                // The surface with its holes closed tells the two ways apart.
                let outlines: Vec<ExPolygon> = (here.iter())
                    .map(|piece| ExPolygon {
                        contour: Polygon {
                            points: piece.contour.points.clone(),
                        },
                        holes: Vec::new(),
                    })
                    .collect();
                let outline = edge_clip::union_ex(&outlines)?;
                grown = if self.direction == GrowthDirection::Inward {
                    edge_clip::intersection(&grown, &outline)?
                } else {
                    edge_clip::difference(&grown, &edge_clip::difference(&outline, &here)?)?
                };
            }
            let allowed = if self.margin > 0 {
                edge_clip::offset(&inside, -self.margin, Join::MITER)?
            } else {
                inside
            };
            all.extend(edge_clip::intersection(&grown, &allowed)?);
        }
        Ok(all)
    }
}
