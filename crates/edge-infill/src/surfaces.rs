use std::collections::BTreeMap;

use edge_clip::{ClipError, Join};
use edge_extrusion::Landing;
use edge_geom::{Coord, ExPolygon, Point2};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// Nothing above: the visible top of the part.
    Top,
    /// On the bed.
    Bottom,
    /// Nothing below, and not on the bed.
    Bridge,
    /// Nothing below but support material, and laid as a bottom
    /// (`over_support_surfaces`, the reference's `stBottomOverSupport`).
    OverSupport,
    /// Inside the part but within the shell under a top or over a bottom.
    InternalSolid,
    /// Solid that has only sparse fill beneath it, and is laid as a bridge
    /// from one of that fill's lines to the next.
    InternalBridge,
    /// Inside the part, filled at the sparse density.
    Sparse,
}

/// One area to fill and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub kind: SurfaceKind,
    pub area: ExPolygon,
    /// The direction its lines are to run, in radians counter-clockwise
    /// from +x, where the surface has one of its own: a bridge runs from
    /// one support to the other. None leaves it to the fill.
    pub angle: Option<f64>,
}

impl Surface {
    pub(crate) fn new(kind: SurfaceKind, area: ExPolygon) -> Self {
        Self {
            kind,
            area,
            angle: None,
        }
    }
}

/// How the solid layers under a top face and over a bottom one are found
/// (`ensure_vertical_shell_thickness`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ensure {
    /// `ensure_all`: the walls are to be as thick measured straight up as
    /// they are sideways, with solid lines this far apart. Whatever of a
    /// layer's fill is not over and under the fill of the layers within a
    /// shell of it is made solid (PrintObject.cpp `discover_vertical_shells`).
    All(Coord),
    /// `ensure_moderate`: what lies under or over a face, walls and all, and
    /// where that is narrower than six solid lines, that much round it.
    Moderate,
    /// `ensure_critical_only`: the same, less strips narrower than two fifths
    /// of an outer wall, and no further than the first layer with no fill
    /// there.
    CriticalOnly,
    /// `none`: as `ensure_critical_only`, but strips narrower than a whole
    /// outer wall are left out, and what is narrower than two solid lines is
    /// widened by one.
    None,
}

/// What classification needs to know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shells {
    /// Solid layers at a top surface, counting the surface itself.
    pub top_layers: usize,
    /// Solid layers at a bottom surface, counting the surface itself.
    pub bottom_layers: usize,
    /// The least a shell under a top surface is to measure, in mm, the
    /// surface's own layer included (`top_shell_thickness`): where
    /// `top_layers` of them come to less, further layers are made solid
    /// until it is reached. Zero leaves the count to say.
    pub top_thickness: f64,
    /// The same over a bottom surface (`bottom_shell_thickness`).
    pub bottom_thickness: f64,
    /// Sparse fill density from 0 to 1. At 1 everything inside is solid.
    pub sparse_density: f64,
    /// Exposed strips narrower than twice this are ignored; the reference
    /// uses a tenth of the external wall width.
    pub opening: Coord,
    /// How closely walls that lean are backed by solid fill.
    pub ensure: Ensure,
    /// How wide solid lines inside the part are, and how wide those and an
    /// outer wall are on the first layer. Not read with [`Ensure::All`].
    pub solid_width: Coord,
    pub first_solid_width: Coord,
    pub first_outer_width: Coord,
    /// The outer wall's line spacing. With [`Ensure::All`] and a shell of
    /// one layer, the face itself, the fill this far round a face on its
    /// own layer is made solid, so that the face is held at its edges.
    pub outer_spacing: Coord,
    /// The outer wall's line width: a crack where a layer's top and bottom
    /// faces meet narrower than three of them is a top on any layer but
    /// the first.
    pub outer_width: Coord,
    /// Set where a bridge gets a second layer of bridge over it
    /// (`enable_extra_bridge_layer` for bridges over air): the least
    /// half-width of bridge worth a second layer, which the reference
    /// takes to be the width of the walls.
    pub second_bridge: Option<Coord>,
    /// Set where each filament's share is its own shell
    /// (`interface_shells`, or a bounded paint depth with
    /// `paint_depth_solid_interfaces`): a face is then where the share has
    /// none of itself above or below, even where another filament's share
    /// is, and a face that rests on another share is a bottom and not a
    /// bridge (PrintObject.cpp `detect_surfaces_type`).
    pub interface: bool,
    /// Whether what has nothing below it sits right on supports, no gap
    /// between: it is laid as a bottom then, not as a bridge.
    pub held_up: bool,
    /// How far top faces are grown over what lies beside them
    /// (`top_surface_expansion`), and bottom ones above the first layer
    /// (`bottom_surface_expansion`).
    pub top_growth: Option<crate::Growth>,
    pub bottom_growth: Option<crate::Growth>,
}

/// How closely lines lie on a layer: the thinner it is, the further apart
/// lines of one width are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacings {
    /// Of solid fill inside the part, for [`Ensure::All`].
    pub solid: Coord,
    /// Of the outer wall, for [`Shells::outer_spacing`].
    pub outer: Coord,
}

/// The one set of walls a layer would have were it all in one filament.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallsAround {
    /// From the outline to where the fill would start, in scaled units,
    /// which may be half a one.
    pub depth: f64,
    /// The least distance between two of its walls.
    pub spacing: Coord,
}

/// An object in more than one region, with the one set of walls it would
/// have and its islands by layer, as printed.
#[derive(Clone, Copy, Debug)]
pub struct Walled<'a> {
    /// By layer, the last for every layer after it.
    pub walls: &'a [WallsAround],
    pub islands: &'a [Vec<ExPolygon>],
}

/// What `each` has for a layer: its own, or the last one.
fn of_layer<T>(each: &[T], layer: usize) -> Option<&T> {
    each.get(layer).or(each.last())
}

/// Each of `count` layers' area inside the walls taken over every filament:
/// `by_filament[f][i]` is filament `f`'s on layer `i`. Where filaments meet
/// inside a part each has walls of its own; for the objects `walled` the
/// area inside one set of walls around the whole object counts as well, so
/// that those inner walls are not taken for the part's shell. This is the
/// `holes` of the reference's `PrintObject::discover_vertical_shells`, which
/// goes object by object: one that is a single region has the walls that
/// are there and no others, whatever stands beside it.
pub fn inside_walls(
    by_filament: &[Vec<&[ExPolygon]>],
    count: usize,
    walled: &[Walled<'_>],
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    (0..count)
        .into_par_iter()
        .map(|layer| {
            let mut all: Vec<ExPolygon> = by_filament
                .iter()
                .flat_map(|own| own[layer].iter().cloned())
                .collect();
            for Walled { walls, islands } in walled {
                let Some(walls) = of_layer(walls, layer) else {
                    continue;
                };
                // The layer's pieces are made to merge by growing them first.
                let merge = 0.3 * walls.spacing as f64;
                all.extend(edge_clip::offset2(
                    &islands[layer],
                    merge.round() as Coord,
                    -(walls.depth + merge).round() as Coord,
                    Join::MITER,
                )?);
            }
            if by_filament.len() > 1 || !walled.is_empty() {
                edge_clip::union_ex(&all)
            } else {
                Ok(all)
            }
        })
        .collect()
}

/// A layer's top faces and its bottom faces.
pub type Faces = (Vec<ExPolygon>, Vec<ExPolygon>);

/// Where each layer's cross-section has nothing above it, and nothing
/// below it (PrintObject::detect_surfaces_type). With no shell layers of
/// a kind, that kind of face gets no special treatment at all.
pub(crate) fn faces(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    shells: &Shells,
) -> Result<Vec<Faces>, ClipError> {
    Ok(faces_over(slices, outlines, shells, None)?.0)
}

/// Each layer's faces ([`faces`]); which of its bottom ones come to lie on
/// support material; and the ground beneath that a bridge or a face on
/// support was grown over, and is laid as such all the same.
type FacesOver = (Vec<Faces>, Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>);

fn faces_over(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    shells: &Shells,
    over: Option<&OverSupport<'_>>,
) -> Result<FacesOver, ClipError> {
    let count = slices.len();
    let open = |area: &[ExPolygon]| edge_clip::opening(area, shells.opening, Join::MITER);
    let exposed = |layer: usize, neighbour: Option<usize>| match neighbour {
        Some(neighbour) => open(&edge_clip::difference(slices[layer], outlines[neighbour])?),
        None => Ok(slices[layer].to_vec()),
    };
    let found = (0..count)
        .into_par_iter()
        .map(|layer| {
            let below = layer.checked_sub(1);
            let mut bottom = if shells.bottom_layers == 0 {
                Vec::new()
            } else {
                exposed(layer, below)?
            };
            // With shells of each share's own, also what rests on
            // another share.
            if let Some(below) = below.filter(|_| shells.interface && shells.bottom_layers > 0) {
                let on_other = open(&edge_clip::difference(
                    &edge_clip::intersection(slices[layer], outlines[below])?,
                    slices[below],
                )?)?;
                // Pieces of their own beside what hangs: a crack is judged
                // by the piece it lies in.
                bottom.extend(on_other);
            }
            let above = Some(layer + 1).filter(|&above| above < count);
            let mut top = if shells.top_layers == 0 {
                Vec::new()
            } else if shells.interface {
                match above {
                    Some(above) => open(&edge_clip::difference(slices[layer], slices[above])?)?,
                    None => slices[layer].to_vec(),
                }
            } else {
                exposed(layer, above)?
            };
            // A single-layer-thick area is both; it is laid as a bottom,
            // except that above the first layer a crack of it narrower
            // than three outer walls is a top, unless it lies within a
            // larger bottom that has room beside it
            // (PrintObject.cpp `detect_surfaces_type`). Not where no tops
            // are laid: the reference leaves it to them all the same, and
            // makes sparse fill of them afterwards, over nothing.
            if !top.is_empty() && !bottom.is_empty() {
                // Piece by piece where there are bottoms of two kinds: what
                // hangs and what rests on another share meet at an edge, and
                // would else be found as one crack across it.
                let cracks = if shells.interface {
                    let mut cracks = Vec::new();
                    for piece in &bottom {
                        cracks.extend(edge_clip::intersection(&top, std::slice::from_ref(piece))?);
                    }
                    cracks
                } else {
                    edge_clip::intersection(&top, &bottom)?
                };
                if !cracks.is_empty() {
                    if layer > 0 && shells.outer_width > 0 {
                        bottom = small_cracks_to_top(&cracks, bottom, shells.outer_width)?;
                    }
                    top = edge_clip::difference(&top, &bottom)?;
                }
            }
            // Told apart before any is grown: each is grown as what it is.
            let (mut landed, mut spans) = (Vec::new(), Vec::new());
            if let Some(below) = below
                && !bottom.is_empty()
            {
                let mut air = if shells.interface {
                    edge_clip::difference(&bottom, outlines[below])?
                } else {
                    bottom.clone()
                };
                if let Some(over) = over {
                    (landed, air) = over.split(layer, &air)?;
                }
                if let Some(growth) = &shells.bottom_growth {
                    // Bridges first, then what rests on another share, and
                    // last what lies on support (PrintObject.cpp).
                    let on_other = if shells.interface {
                        edge_clip::intersection(&bottom, outlines[below])?
                    } else {
                        Vec::new()
                    };
                    let on_support = landed.clone();
                    for (kind, seeds) in [air, on_other, on_support].iter().enumerate() {
                        let claimed: Vec<ExPolygon> = top.iter().chain(&bottom).cloned().collect();
                        let grown = growth.bottom(seeds, slices[layer], &claimed)?;
                        if kind != 1 {
                            spans.extend(grown.iter().cloned());
                        }
                        if kind == 2 {
                            landed.extend(grown.iter().cloned());
                        }
                        bottom.extend(grown);
                    }
                }
            }
            if let Some(growth) = &shells.top_growth
                && !top.is_empty()
            {
                top = growth.top(&top, slices[layer], &bottom, layer == 0)?;
            }
            Ok(((top, bottom), landed, spans))
        })
        .collect::<Result<Vec<(Faces, Vec<ExPolygon>, Vec<ExPolygon>)>, ClipError>>()?;
    let (mut faces, mut landed, mut spans) = (Vec::new(), Vec::new(), Vec::new());
    for (own, on, ground) in found {
        faces.push(own);
        landed.push(on);
        spans.push(ground);
    }
    // With a second layer asked for over bridges, what lies on a bridge
    // is laid as a bridge too, but not what lies on a face on support.
    if let Some(narrow) = shells.second_bridge {
        faces = crate::bridges::second_bridge_layers(slices, faces, &landed, narrow)?;
    }
    Ok((faces, landed, spans))
}

/// `bottom` less the cracks narrower than three outer walls (each grown by
/// one and a half), but for one that lies within a piece of `bottom`
/// more than twice its size with room for a line beside it.
fn small_cracks_to_top(
    cracks: &[ExPolygon],
    bottom: Vec<ExPolygon>,
    outer_width: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    let threshold = (1.5 * outer_width as f64) as Coord;
    // With each piece, whether a cut that does not meet it gives it back just
    // as it is. The first may still tidy its outline; after that, only the
    // pieces near a crack have to be cut, of what may be hundreds of each.
    let mut bottom: Vec<(ExPolygon, bool)> =
        bottom.into_iter().map(|piece| (piece, false)).collect();
    for crack in cracks {
        let only = std::slice::from_ref(crack);
        if !edge_clip::offset(only, -threshold, Join::MITER)?.is_empty() {
            continue;
        }
        let crack_area = crack.area_mm2();
        let mut within_larger = false;
        for (piece, _) in &bottom {
            if piece.area_mm2() <= crack_area * 2.0 || !piece.may_reach(crack, 4 * SAFETY) {
                continue;
            }
            let piece = std::slice::from_ref(piece);
            let grown = edge_clip::offset(piece, SAFETY, Join::MITER)?;
            if edge_clip::difference(only, &grown)?.is_empty()
                && !edge_clip::offset(
                    &edge_clip::difference(piece, only)?,
                    -threshold,
                    Join::MITER,
                )?
                .is_empty()
            {
                within_larger = true;
                break;
            }
        }
        if within_larger {
            continue;
        }
        // Piece by piece, so that those that touch stay apart for the next.
        let around = edge_clip::offset(only, threshold, Join::MITER)?;
        let mut left = Vec::with_capacity(bottom.len());
        for (piece, settled) in bottom {
            let near = piece.may_reach(crack, 4 * threshold);
            if settled && !near {
                left.push((piece, true));
                continue;
            }
            let cut = edge_clip::difference(std::slice::from_ref(&piece), &around)?;
            let settled = !near && cut == [piece];
            left.extend(cut.into_iter().map(|piece| (piece, settled)));
        }
        bottom = left;
    }
    Ok(bottom.into_iter().map(|(piece, _)| piece).collect())
}

/// The part of each layer's cross-section that is neither a top face nor
/// a bottom one, walls and all: what the reference calls its internal
/// slices, where a move between fill lines needs no retraction
/// (RetractWhenCrossingPerimeters.cpp `travel_inside_internal_regions`).
/// `slices` and `outlines` are as for `classify`.
pub fn internal(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    shells: &Shells,
    over: Option<&OverSupport<'_>>,
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    assert_eq!(slices.len(), outlines.len(), "one outline per layer");
    let (faces, _, _) = faces_over(slices, outlines, shells, over)?;
    slices
        .par_iter()
        .zip(faces)
        .map(|(slices, (top, bottom))| {
            if top.is_empty() && bottom.is_empty() {
                return Ok(slices.to_vec());
            }
            let exposed: Vec<ExPolygon> = top.into_iter().chain(bottom).collect();
            edge_clip::difference(slices, &exposed)
        })
        .collect()
}

/// What comes to lie on support material, for [`classify`].
#[derive(Clone, Copy, Debug)]
pub struct OverSupport<'a> {
    /// Which of each layer's overhangs do.
    pub layers: &'a [Landing],
    /// The supports leave out what is under a bridge shorter than this both
    /// ways; 0 for none left out.
    pub bridgeable: Coord,
    /// How much of a face's size its walls take up on both sides together:
    /// the supports measure the fill between them.
    pub walls: Coord,
}

impl OverSupport<'_> {
    /// Faces over air on a layer told apart into those that come to lie on
    /// support material and those that stay over air (PrintObject.cpp
    /// `detect_surfaces_type`, "over-support surfaces").
    pub fn split(&self, layer: usize, faces: &[ExPolygon]) -> Result<Faces, ClipError> {
        let landing = self.layers.get(layer).unwrap_or(&Landing::Nowhere);
        if *landing == Landing::Nowhere {
            return Ok((Vec::new(), faces.to_vec()));
        }
        let size = |face: &ExPolygon, of: fn(&Point2) -> Coord| {
            let along = face.contour.points.iter().map(of);
            along.clone().max().unwrap_or(0) - along.min().unwrap_or(0)
        };
        let bridged = |face: &ExPolygon| {
            self.bridgeable > 0
                && size(face, |point| point.x) - self.walls < self.bridgeable
                && size(face, |point| point.y) - self.walls < self.bridgeable
        };
        let (mut over, mut air) = (Vec::new(), Vec::new());
        for face in faces {
            let own = std::slice::from_ref(face);
            let on = match landing {
                _ if bridged(face) => Vec::new(),
                Landing::Nowhere => Vec::new(),
                Landing::Everywhere => own.to_vec(),
                Landing::On(areas) => edge_clip::intersection(own, areas)?,
                Landing::Off(areas) => edge_clip::difference(own, areas)?,
            };
            if on.is_empty() {
                air.push(face.clone());
            } else {
                if *landing != Landing::Everywhere {
                    air.extend(edge_clip::difference(own, &on)?);
                }
                over.extend(on);
            }
        }
        Ok((over, air))
    }
}

/// Splits each layer's infill area by what it is, all that hangs over air
/// as a bridge ([`classify_over`]). `slices[i]` is layer
/// `i`'s cross-section as printed, `outlines[i]` its cross-section as
/// modelled, `infill[i]` the part of the slice left inside the walls, and
/// `inside[i]` the layer's area inside the walls over every filament
/// (`inside_walls`), which is read only with [`Ensure::All`].
/// `heights[i]` is how thick layer `i` is, in mm: a shell is as many
/// layers as its count, and as many more as its thickness takes.
/// The two cross-sections differ only where a layer was shrunk for the
/// elephant's foot: a layer is compared with its neighbours as modelled, so
/// the shrinking does not make the layer above look like an overhang. A layer's surfaces do not overlap and together cover its
/// infill area, except that sparse areas are left out at zero density.
pub fn classify(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    infill: &[&[ExPolygon]],
    inside: &[Vec<ExPolygon>],
    heights: &[f64],
    shells: &Shells,
) -> Result<Vec<Vec<Surface>>, ClipError> {
    classify_over(
        slices,
        outlines,
        infill,
        inside,
        heights,
        shells,
        None,
        &[],
        None,
        &[],
    )
}

/// A region's faces as they make a shell with [`Ensure::All`], for the
/// other regions of its object (`cache_top_botom_regions` in
/// `discover_vertical_shells`, PrintObject.cpp, which gathers them over
/// all regions unless each is a shell of its own). `spacings` are each
/// layer's, or none where all are as `shells` has them.
pub fn shell_faces(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    shells: &Shells,
    over: Option<&OverSupport<'_>>,
    spacings: &[Spacings],
) -> Result<Vec<Faces>, ClipError> {
    let spacing = match shells.ensure {
        Ensure::All(spacing) => spacing,
        _ => shells.solid_width,
    };
    let spacing = |layer| of_layer(spacings, layer).map_or(spacing, |own| own.solid);
    grown_for_shell(&faces_over(slices, outlines, shells, over)?.0, &spacing)
}

/// Each layer's faces grown by a twentieth of a solid line's spacing.
fn grown_for_shell(
    faces: &[Faces],
    spacing: &(dyn Fn(usize) -> Coord + Sync),
) -> Result<Vec<Faces>, ClipError> {
    let grown = |face: &[ExPolygon], by: Coord| {
        if face.is_empty() {
            Ok(Vec::new())
        } else {
            edge_clip::offset(face, by, Join::MITER)
        }
    };
    (faces.par_iter().enumerate())
        .map(|(layer, (top, bottom))| {
            let by = (0.05 * spacing(layer) as f64) as Coord;
            Ok((grown(top, by)?, grown(bottom, by)?))
        })
        .collect()
}

/// Which object of a plate a place is in.
pub type ObjectOf<'a> = dyn Fn(Point2) -> usize + Sync + 'a;

/// [`classify`], with what lies on support material laid as a bottom, and
/// `beside` the faces of the object's other regions ([`shell_faces`]) and
/// `object_of` which object a place is in, where there are several.
/// `spacings` are each layer's, or none where all are as `shells` has them.
#[allow(clippy::too_many_arguments)]
pub fn classify_over(
    slices: &[&[ExPolygon]],
    outlines: &[&[ExPolygon]],
    infill: &[&[ExPolygon]],
    inside: &[Vec<ExPolygon>],
    heights: &[f64],
    shells: &Shells,
    over: Option<&OverSupport<'_>>,
    beside: &[&[Faces]],
    object_of: Option<&ObjectOf<'_>>,
    spacings: &[Spacings],
) -> Result<Vec<Vec<Surface>>, ClipError> {
    assert_eq!(slices.len(), infill.len(), "one infill area per layer");
    assert_eq!(slices.len(), heights.len(), "one height per layer");
    let ensured = match shells.ensure {
        Ensure::All(spacing) => Some(spacing),
        _ => None,
    };
    if ensured.is_some() {
        assert_eq!(slices.len(), inside.len(), "one area inside per layer");
    }
    assert_eq!(slices.len(), outlines.len(), "one outline per layer");
    let count = slices.len();

    let (faces, landed, spans) = faces_over(slices, outlines, shells, over)?;
    // With walls kept thick, the faces a shell is made from are each
    // grown by a twentieth of a solid line's spacing first, so that the
    // faces of neighbouring layers on a slope, which meet edge to edge,
    // are made one (`top_bottom_expansion_coeff` in
    // `discover_vertical_shells`, PrintObject.cpp): a shell is then
    // opened as a whole and not as so many strips each too narrow to keep.
    let grown_faces: Vec<Faces> = match ensured {
        Some(spacing) => {
            let spacing = |layer| of_layer(spacings, layer).map_or(spacing, |own| own.solid);
            grown_for_shell(&faces, &spacing)?
        }
        None => Vec::new(),
    };
    let reach = Reach::new(
        heights,
        (shells.top_layers, shells.bottom_layers),
        (shells.top_thickness, shells.bottom_thickness),
    );
    let mut classified = (0..count)
        .into_par_iter()
        .map(|layer| {
            let area = infill[layer];
            let mut surfaces = Vec::new();
            if area.is_empty() {
                return Ok(surfaces);
            }
            let (top, bottom) = &faces[layer];
            let mut push = |kind, areas: Vec<ExPolygon>| {
                surfaces.extend(areas.into_iter().map(|area| Surface::new(kind, area)));
            };
            // Most layers have nothing exposed; those skip clipping entirely.
            let within = |faces: &[ExPolygon]| {
                if faces.is_empty() {
                    Ok(Vec::new())
                } else {
                    edge_clip::intersection(area, faces)
                }
            };
            push(SurfaceKind::Top, within(top)?);
            // What sits right on supports is a plain bottom, whether what
            // lands on supports is told apart or not: the reference takes
            // only bridges for that (`stBottomOverSupport`).
            let (over_air, landed) = if shells.held_up {
                (SurfaceKind::Bottom, &[][..])
            } else {
                (SurfaceKind::Bridge, landed[layer].as_slice())
            };
            if layer == 0 {
                push(SurfaceKind::Bottom, within(bottom)?);
            } else if shells.interface && !bottom.is_empty() {
                // What rests on another share is a bottom; only what
                // rests on nothing is a bridge.
                let bottom = within(bottom)?;
                // What rests on nothing, or was grown from what does.
                let carried = edge_clip::difference(outlines[layer - 1], &spans[layer])?;
                let mut air = edge_clip::difference(&bottom, &carried)?;
                if !landed.is_empty() {
                    push(
                        SurfaceKind::OverSupport,
                        edge_clip::intersection(&air, landed)?,
                    );
                    air = edge_clip::difference(&air, landed)?;
                }
                push(over_air, air);
                push(
                    SurfaceKind::Bottom,
                    edge_clip::intersection(&bottom, &carried)?,
                );
            } else if !landed.is_empty() {
                push(SurfaceKind::OverSupport, within(landed)?);
                push(over_air, edge_clip::difference(&within(bottom)?, landed)?);
            } else {
                push(over_air, within(bottom)?);
            }

            let internal = if top.is_empty() && bottom.is_empty() {
                area.to_vec()
            } else {
                let exposed: Vec<ExPolygon> = top.iter().chain(bottom).cloned().collect();
                edge_clip::difference(area, &exposed)?
            };

            // The shell: what lies under a top face within the next
            // `top_layers - 1` layers up, or over a bottom face within the
            // next `bottom_layers - 1` layers down, and in as many more
            // as the thickness asked of a shell takes.
            let (above, below) = (reach.above(layer), reach.below(layer));
            let own = of_layer(spacings, layer);
            let ensured = ensured.map(|spacing| own.map_or(spacing, |own| own.solid));
            let outer_spacing = own.map_or(shells.outer_spacing, |own| own.outer);
            // With walls kept thick, a face with no shell layers beyond
            // itself is held at its edges: the fill an outer wall's
            // spacing round it, under the layer over a top or on the
            // layer under a bottom, is shell too
            // (`discover_vertical_shells`, PrintObject.cpp, where no
            // layer's faces are projected onto this one).
            let mut shell: Vec<ExPolygon> = Vec::new();
            if ensured.is_some() {
                let of = (above.clone().flat_map(|other| &grown_faces[other].0))
                    .chain(below.clone().flat_map(|other| &grown_faces[other].1));
                shell.extend(of.cloned());
                // The faces of the object's other regions make a shell of
                // this one as well: what is under a cap in another
                // filament holds the cap.
                for others in beside {
                    let of = (above.clone().flat_map(|other| &others[other].0))
                        .chain(below.clone().flat_map(|other| &others[other].1));
                    shell.extend(of.cloned());
                }
                let (top, bottom) = &grown_faces[layer];
                let mut held = |face: &[ExPolygon], next: usize| -> Result<(), ClipError> {
                    if !face.is_empty() {
                        shell.extend(edge_clip::intersection(
                            &edge_clip::offset(face, outer_spacing, Join::MITER)?,
                            outlines[next],
                        )?);
                    }
                    Ok(())
                };
                if shells.top_layers > 0 && above.is_empty() && layer + 1 < count {
                    held(top, layer + 1)?;
                }
                if shells.bottom_layers > 0 && below.is_empty() && layer > 0 {
                    held(bottom, layer - 1)?;
                }
            }

            let (solid, sparse) = if shells.sparse_density >= 1.0 {
                (internal, Vec::new())
            } else if let Some(spacing) = ensured {
                // What the fill of every layer within a shell of this
                // one covers; the rest of this layer's fill lies under or
                // over their walls and is part of the shell.
                let mut covered = inside[layer].clone();
                for other in above.chain(below) {
                    if covered.is_empty() {
                        break;
                    }
                    covered = edge_clip::intersection(&covered, &inside[other])?;
                }
                let mut kept = if shell.is_empty() {
                    Vec::new()
                } else {
                    edge_clip::intersection(&internal, &shell)?
                };
                kept.extend(edge_clip::difference(&internal, &covered)?);
                if kept.is_empty() {
                    (Vec::new(), internal)
                } else {
                    let object = match (layer.checked_sub(1), outlines.get(layer + 1)) {
                        (Some(lower), Some(upper)) => {
                            edge_clip::intersection(outlines[lower], upper)?
                        }
                        _ => Vec::new(),
                    };
                    let regular = regularized(&kept, &internal, &object, spacing)?;
                    (
                        edge_clip::intersection(&internal, &regular)?,
                        edge_clip::difference(&internal, &regular)?,
                    )
                }
            } else {
                // Told from the faces of its neighbours below.
                (Vec::new(), internal)
            };
            // At no density at all what is left is empty, and is kept as a
            // surface nothing is laid on, as the reference keeps it: solid
            // fill over it hangs in the air and is laid as a bridge.
            push(SurfaceKind::InternalSolid, solid);
            push(SurfaceKind::Sparse, sparse);
            Ok(surfaces)
        })
        .collect::<Result<Vec<Vec<Surface>>, ClipError>>()?;
    if ensured.is_none() && shells.sparse_density < 1.0 {
        let faces = (0..count)
            .into_par_iter()
            .map(|layer| told_apart(layer, &faces, &landed, &spans, outlines, shells))
            .collect::<Result<Vec<_>, ClipError>>()?;
        back_faces(&mut classified, &faces, &reach, shells, object_of)?;
    }
    Ok(classified)
}

/// A layer's faces, walls and all, each kind by itself: the top ones, and
/// what rests on another share, what hangs and what lies on support.
fn told_apart(
    layer: usize,
    faces: &[Faces],
    landed: &[Vec<ExPolygon>],
    spans: &[Vec<ExPolygon>],
    outlines: &[&[ExPolygon]],
    shells: &Shells,
) -> Result<[Vec<ExPolygon>; 4], ClipError> {
    let (top, bottom) = &faces[layer];
    let (mut rests, mut hangs, mut landed) = (Vec::new(), bottom.clone(), landed[layer].clone());
    if layer > 0 && shells.interface && !bottom.is_empty() {
        let carried = edge_clip::difference(outlines[layer - 1], &spans[layer])?;
        rests = edge_clip::intersection(bottom, &carried)?;
        hangs = edge_clip::difference(bottom, &carried)?;
    }
    if shells.held_up {
        // All of it is a plain bottom.
        rests.append(&mut hangs);
        landed.clear();
    } else if !landed.is_empty() {
        landed = edge_clip::intersection(&landed, &hangs)?;
        hangs = edge_clip::difference(&hangs, &landed)?;
    }
    Ok([top.clone(), rests, hangs, landed])
}

/// `ClipperSafetyOffset`.
const SAFETY: Coord = 10;

/// Makes solid what of the sparse fill lies within a shell under a top face
/// or over a bottom one (PrintObject.cpp `discover_horizontal_shells`).
/// `faces` are each layer's by kind, the top ones first.
///
/// The reference goes from face to face and changes the layers as it goes.
/// It only ever turns sparse fill solid, and looks at both as one, so no
/// face's shell depends on another's and each can be found by itself.
///
/// A shell may end where a layer has nothing of it, so each object's faces
/// are gone through by themselves: another object's shell goes on.
fn back_faces(
    layers: &mut [Vec<Surface>],
    faces: &[[Vec<ExPolygon>; 4]],
    reach: &Reach,
    shells: &Shells,
    object_of: Option<&ObjectOf<'_>>,
) -> Result<(), ClipError> {
    let internal: Vec<Vec<ExPolygon>> = (layers.iter())
        .map(|layer| {
            (layer.iter())
                .filter(|surface| surface.kind == SurfaceKind::Sparse)
                .map(|surface| surface.area.clone())
                .collect()
        })
        .collect();
    let found = (faces.par_iter().enumerate())
        .map(|(layer, kinds)| {
            let mut made = Vec::new();
            for (kind, face) in kinds.iter().enumerate() {
                if !face.is_empty() {
                    let behind: Vec<usize> = if kind == 0 {
                        reach.under_top(layer).collect()
                    } else {
                        reach.over_bottom(layer).collect()
                    };
                    let mut own: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
                    for piece in face {
                        let at = piece.contour.points.first();
                        let object = at.zip(object_of).map_or(0, |(at, of)| of(*at));
                        own.entry(object).or_default().push(piece.clone());
                    }
                    for face in own.values() {
                        back_face(face, layer, &behind, &internal, shells, &mut made)?;
                    }
                }
            }
            Ok(made)
        })
        .collect::<Result<Vec<_>, ClipError>>()?;
    let mut solid: Vec<Vec<ExPolygon>> = vec![Vec::new(); layers.len()];
    for (layer, areas) in found.into_iter().flatten() {
        solid[layer].extend(areas);
    }
    (layers.par_iter_mut().zip(solid).zip(&internal)).try_for_each(
        |((surfaces, solid), internal)| {
            if solid.is_empty() {
                return Ok(());
            }
            // The shells of neighbouring faces on a slope meet along a line,
            // to the nanometre, and end on the outline: grown by a hair,
            // they are made one, and no thread of sparse fill is left
            // between, which would join patches too small for a pattern of
            // their own (`diff_ex` with `ApplySafetyOffset::Yes` there).
            let grown = edge_clip::offset(&edge_clip::union_ex(&solid)?, SAFETY, Join::MITER)?;
            let solid = edge_clip::intersection(internal, &grown)?;
            let sparse = edge_clip::difference(internal, &grown)?;
            surfaces.retain(|surface| surface.kind != SurfaceKind::Sparse);
            for (kind, areas) in [
                (SurfaceKind::InternalSolid, solid),
                (SurfaceKind::Sparse, sparse),
            ] {
                surfaces.extend(areas.into_iter().map(|area| Surface::new(kind, area)));
            }
            Ok(())
        },
    )
}

/// The shell of one kind of `face` on layer `from`, on each of the layers
/// `behind` it from the nearest on, whose fill is `internal`.
fn back_face(
    face: &[ExPolygon],
    from: usize,
    behind: &[usize],
    internal: &[Vec<ExPolygon>],
    shells: &Shells,
    made: &mut Vec<(usize, Vec<ExPolygon>)>,
) -> Result<(), ClipError> {
    const SHARP: Join = Join::Miter { limit: 5.0 };
    let narrower = |area: &[ExPolygon], margin: Coord| {
        if margin <= 0 || area.is_empty() {
            return Ok(Vec::new());
        }
        let wide = edge_clip::offset2(area, -margin, margin + SAFETY, SHARP)?;
        edge_clip::difference(area, &wide)
    };
    // Strips under or over a wall that leans are no part of the shell where
    // they are narrower than twice this much of an outer wall; with no fill
    // behind them at all, narrower than two of them.
    let hollow = shells.sparse_density <= 0.0;
    let least = match shells.ensure {
        _ if hollow => 1.0,
        Ensure::None => 0.5,
        Ensure::CriticalOnly => 0.2,
        Ensure::Moderate | Ensure::All(_) => 0.0,
    };
    let lines = if shells.ensure == Ensure::None { 1 } else { 3 };
    let margin = lines
        * if from == 0 {
            shells.first_solid_width
        } else {
            shells.solid_width
        };
    let mut area = face.to_vec();
    for &layer in behind {
        let mut solid = edge_clip::intersection(&area, &internal[layer])?;
        if solid.is_empty() {
            if least > 0.0 {
                break;
            }
            continue;
        }
        if least > 0.0 {
            let outer = if layer == 0 {
                shells.first_outer_width
            } else {
                shells.outer_width
            };
            let narrow = narrower(&solid, (least * outer as f64) as Coord)?;
            if !narrow.is_empty() {
                // And no layer further on has any there.
                solid = edge_clip::difference(&solid, &narrow)?;
                area.clone_from(&solid);
            }
        }
        // What is too narrow to be laid well is widened.
        let narrow = narrower(&solid, margin)?;
        if !narrow.is_empty() {
            solid.extend(edge_clip::intersection(
                &edge_clip::offset(&narrow, margin, Join::MITER)?,
                &internal[layer],
            )?);
        }
        if !solid.is_empty() {
            made.push((layer, solid));
        }
    }
    Ok(())
}

/// `EPSILON` (libslic3r.h), which the reference compares heights by.
const SAME: f64 = 1e-4;

/// Which layers' faces each layer is shell to: those within the count of
/// layers a shell has, and those near enough that the layers between
/// come to less than the thickness asked of it. So the reference walks
/// from a layer in `PrintObject::discover_vertical_shells`, and from a
/// face, by the same test, in `discover_horizontal_shells`
/// (PrintObject.cpp): layers are added until the shell is at least as
/// thick as asked, each at the height it has, and with no layers of a
/// kind asked for there is no shell of that kind whatever its thickness.
struct Reach {
    /// For a top shell and a bottom shell: how many layers, and how
    /// many mm at the least.
    layers: (usize, usize),
    thickness: (f64, f64),
    /// The bottom of each layer and the top of the last, in mm.
    levels: Vec<f64>,
}

impl Reach {
    fn new(heights: &[f64], layers: (usize, usize), thickness: (f64, f64)) -> Self {
        let mut levels = Vec::with_capacity(heights.len() + 1);
        let mut level = 0.0;
        levels.push(level);
        for height in heights {
            level += height;
            levels.push(level);
        }
        Self {
            layers,
            thickness,
            levels,
        }
    }

    fn count(&self) -> usize {
        self.levels.len() - 1
    }

    /// The layers that are shell under a top face on `layer`, down from it,
    /// and those over a bottom one, up from it.
    fn under_top(&self, layer: usize) -> impl Iterator<Item = usize> {
        (0..layer)
            .rev()
            .take_while(move |under| self.above(*under).contains(&layer))
    }

    fn over_bottom(&self, layer: usize) -> impl Iterator<Item = usize> {
        (layer + 1..self.count()).take_while(move |over| self.below(*over).contains(&layer))
    }

    /// The layers over `layer` whose top faces it is shell under: the
    /// next `top_layers - 1`, and every one after whose top is less than
    /// the thickness above this layer's.
    fn above(&self, layer: usize) -> std::ops::Range<usize> {
        let (count, layers, thickness) = (self.count(), self.layers.0, self.thickness.0);
        let mut end = count.min(layer + layers);
        if layers > 0 {
            let top = |index: usize| self.levels[index + 1];
            while end < count && top(end) - top(layer) < thickness - SAME {
                end += 1;
            }
        }
        (layer + 1).min(end)..end
    }

    /// The layers under `layer` whose bottom faces it is shell over: the
    /// next `bottom_layers - 1` down, and every one before whose bottom
    /// is less than the thickness below this layer's.
    fn below(&self, layer: usize) -> std::ops::Range<usize> {
        let (layers, thickness) = (self.layers.1, self.thickness.1);
        let mut start = layer.saturating_sub(layers.saturating_sub(1));
        if layers > 0 {
            let bottom = |index: usize| self.levels[index];
            while start > 0 && bottom(layer) - bottom(start - 1) < thickness - SAME {
                start -= 1;
            }
        }
        start..layer
    }
}

/// How many layers the shell behind a face is, the face's own among
/// them: for a top face on each layer, and for a bottom face on each.
/// `heights[i]` is how thick layer `i` is, `layers` the count asked of a
/// top shell and of a bottom shell, and `thickness` the least each is to
/// measure in mm. A shell stops where the print does, and with no layers
/// asked for there is none. It is the shell [`classify`] makes solid.
pub fn shell_depths(
    heights: &[f64],
    layers: (usize, usize),
    thickness: (f64, f64),
) -> (Vec<usize>, Vec<usize>) {
    let reach = Reach::new(heights, layers, thickness);
    let count = heights.len();
    let mut top = vec![usize::from(layers.0 > 0); count];
    let mut bottom = vec![usize::from(layers.1 > 0); count];
    for layer in 0..count {
        for face in reach.above(layer) {
            top[face] = top[face].max(face - layer + 1);
        }
        for face in reach.below(layer) {
            bottom[face] = bottom[face].max(layer - face + 1);
        }
    }
    (top, bottom)
}

/// A shell made fit to fill with lines `spacing` apart, as the reference
/// does in `discover_vertical_shells`: strips too narrow for a line are
/// dropped, gaps too narrow for sparse fill are closed, and scattered
/// drops that stand for nothing are removed. `internal` is the fill the
/// shell is part of and `object` what the part has both above and below.
fn regularized(
    shell: &[ExPolygon],
    internal: &[ExPolygon],
    object: &[ExPolygon],
    spacing: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    // A little more than a line, as the reference takes it.
    let line = 1.05 * spacing as f64;
    let narrow = (0.5 * 0.65 * line) as Coord;
    let gap = (0.5 * 1.2 * line) as Coord;
    let overlap = (0.2 * line) as Coord;
    let join = Join::Square;
    let grown = edge_clip::offset2(&edge_clip::union_ex(shell)?, -narrow, narrow + gap, join)?;
    let regular = edge_clip::offset(&grown, overlap - gap, join)?;
    let line_mm = edge_geom::unscaled(line as Coord);
    if regular.iter().all(|drop| drop.area_mm2() >= line_mm * 8.0) {
        return Ok(regular);
    }
    let volume = edge_clip::closing(internal, 100, Join::MITER)?;
    let pieces = |regions: &[ExPolygon]| regions.iter().map(|r| 1 + r.holes.len()).sum::<usize>();
    let mut kept = Vec::with_capacity(regular.len());
    for drop in regular {
        let area = drop.area_mm2();
        let own = std::slice::from_ref(&drop);
        let slight = area < line_mm * 1.5
            || (area < line_mm * 8.0 && edge_clip::difference(own, object)?.is_empty());
        // A drop that takes a whole piece of the fill with it stays.
        let scattered = slight && {
            let around = edge_clip::offset(own, line as Coord, Join::MITER)?;
            pieces(&edge_clip::difference(&volume, &around)?) >= pieces(&volume)
        };
        if !scattered {
            kept.push(drop);
        }
    }
    Ok(kept)
}

/// How far the surfaces that face outward reach into the fill beside
/// them, so that they have something to hold on to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchoring {
    /// How far into sparse fill: the reference's one wall spacing.
    pub into_sparse: Coord,
    /// How far into solid fill, and for a bridge into a top surface: the
    /// reference's width of the walls times the square root of two.
    pub into_solid: Coord,
    /// How much further than `into_solid` a bridge reaches into solid
    /// fill and into a top or bottom surface beside it
    /// (`bridge_expansion_extra`). Zero leaves bridges as they were.
    pub bridge_extra: Coord,
    /// Gaps narrower than twice this left in a grown surface are closed.
    pub closing: Coord,
    /// What is left of a sparse area is made solid when no larger than
    /// this many mm². Zero in a vase, which has no solid fill inside.
    pub minimum_sparse_area: f64,
    /// The direction set for bridges, in radians, and whether it is added
    /// to the one found for each (`bridge_angle`, `relative_bridge_angle`).
    pub bridge_angle: Option<(f64, bool)>,
    /// Whether a direction set for every bridge turns with the object
    /// (`align_infill_direction_to_model`).
    pub align_to_model: bool,
}

/// Makes a layer's sparse fill solid (`extra_solid_infills`, PrintObject.cpp
/// `discover_horizontal_shells`), one area with the solid fill it meets, as
/// that of a shell beside a leaning wall: `process_external_surfaces` takes
/// a layer's solid fill as one (LayerRegion.cpp, `union_ex` of its
/// `stInternalSolid`), so no strip of its own is laid along the seam.
pub fn make_solid(layer: &mut Vec<Surface>) -> Result<(), ClipError> {
    let kind = SurfaceKind::InternalSolid;
    let meets = layer.iter().any(|surface| surface.kind == kind);
    for surface in layer.iter_mut() {
        if surface.kind == SurfaceKind::Sparse {
            surface.kind = kind;
        }
    }
    if meets {
        let solid: Vec<ExPolygon> = (layer.iter())
            .filter(|surface| surface.kind == kind)
            .map(|surface| surface.area.clone())
            .collect();
        layer.retain(|surface| surface.kind != kind);
        let whole = edge_clip::union_ex(&solid)?;
        layer.extend(whole.into_iter().map(|area| Surface::new(kind, area)));
    }
    Ok(())
}

/// Grows each layer's bridges, bottoms and tops into the fill beside
/// them, and gives every bridge the direction that carries it from
/// support to support (`LayerRegion::process_external_surfaces`). The
/// reference grows in waves that cannot leave the area they start in, and
/// so does this.
///
/// `inside` is each layer's area inside its walls where the part is of
/// one region. The gaps closed in a grown surface stay inside it, so that
/// fills on the two sides of a wall are not made one (aceRage/EdgeSlicer
/// #1471, `fill_boundaries`). With several regions it is none: a sliver
/// between two of them is in the fill of neither, and only a surface
/// closed over it covers it.
///
/// `carried` is, for each layer, what of the other regions lies on the
/// layer below: a bridge is held by it as by the fill beside it when its
/// direction is chosen (aceRage/EdgeSlicer#1194). None at all, or an empty
/// list, for a part of one region.
///
/// `anchoring` is by layer, the last for every layer after it.
///
/// `turned_at` is how far the object standing at a point is turned from how
/// it is modelled, in radians.
pub fn anchor(
    surfaces: &[Vec<Surface>],
    inside: Option<&[&[ExPolygon]]>,
    carried: &[Vec<ExPolygon>],
    anchoring: &[Anchoring],
    turned_at: &(dyn Fn(Point2) -> f64 + Sync),
) -> Result<Vec<Vec<Surface>>, ClipError> {
    let join = Join::MITER;
    surfaces
        .par_iter()
        .enumerate()
        .map(|(index, layer)| {
            let inside = inside.map(|inside| inside[index]);
            let Some(anchoring) = of_layer(anchoring, index) else {
                return Ok(layer.clone());
            };
            let of = |kind: SurfaceKind| -> Vec<ExPolygon> {
                layer
                    .iter()
                    .filter(|s| s.kind == kind)
                    .map(|s| s.area.clone())
                    .collect()
            };
            let (bridges, mut bottoms) = (of(SurfaceKind::Bridge), of(SurfaceKind::Bottom));
            let (top, over) = (of(SurfaceKind::Top), of(SurfaceKind::OverSupport));
            // Fill too small to be worth a sparse pattern.
            let small = |area: &ExPolygon| area.area_mm2() <= anchoring.minimum_sparse_area;
            let faces =
                !(bridges.is_empty() && bottoms.is_empty() && top.is_empty() && over.is_empty());
            if !faces && !of(SurfaceKind::Sparse).iter().any(small) {
                return Ok(layer.clone());
            }
            // Each kind of fill grown into is taken whole, its touching
            // pieces made one, as the reference takes it (`union_ex` of
            // each zone in `process_external_surfaces`): a wave crosses
            // from one piece into the next only so.
            let mut top = edge_clip::union_ex(&top)?;
            let mut solid = edge_clip::union_ex(&of(SurfaceKind::InternalSolid))?;
            let mut sparse = edge_clip::union_ex(&of(SurfaceKind::Sparse))?;
            let mut out = Vec::with_capacity(layer.len());

            // A surface with what it gains from each kind of fill beside
            // it, closed up and kept inside the walls.
            // It grows as the reference grows it (`expand_merge_surfaces`,
            // LayerRegion.cpp, by `propagate_waves`,
            // Algorithm/RegionExpansion.cpp): a step at a time within each
            // piece of fill it touches, so that it never jumps the walls
            // between it and fill it does not touch.
            let grown = |surface: &[ExPolygon],
                         into: &[(&[ExPolygon], Coord)]|
             -> Result<Vec<ExPolygon>, ClipError> {
                let mut all = surface.to_vec();
                for (zone, reach) in into {
                    if zone.is_empty() || *reach <= 0 {
                        continue;
                    }
                    let steps = crate::bridges::Waves::of(*reach);
                    for source in surface {
                        for piece in *zone {
                            all.extend(crate::bridges::wave(source, piece, &steps)?);
                        }
                    }
                }
                let closed = edge_clip::closing(&all, anchoring.closing, join)?;
                match inside {
                    Some(inside) => edge_clip::intersection(&closed, inside),
                    None => Ok(closed),
                }
            };

            // Bridges first, each with its own direction, judged by the
            // edges it has no fill beside, and grown as the reference grows
            // them (`expand_bridges_detect_orientations`, LayerRegion.cpp):
            // into solid fill, sparse fill and a top surface beside them,
            // in waves that keep to the area they grow in, and those that
            // grow into one another made one. With extra reach set
            // (`bridge_expansion_extra`) they reach that much further into
            // solid fill and a top surface, and into a bottom surface
            // beside them as well. Different from the reference: a
            // bridge's direction is found from the edges with no fill
            // beside them (`bridge_direction`), and the gaps closed in a
            // grown bridge stay inside the walls as those in any other
            // surface do. The reference keeps only a bridge of a fixed
            // direction there (`expand_merge_surfaces`), not one it turns
            // itself (`merge_bridges`).
            if !bridges.is_empty() {
                let extra = anchoring.bridge_extra > 0;
                if extra {
                    bottoms = edge_clip::union_ex(&bottoms)?;
                }
                let mut beside: Vec<ExPolygon> =
                    solid.iter().chain(&sparse).chain(&top).cloned().collect();
                if extra {
                    beside.extend(bottoms.iter().cloned());
                }
                beside.extend(carried.get(index).into_iter().flatten().cloned());
                let beside = edge_clip::offset(&beside, BESIDE, join)?;
                // The one direction set for every bridge, or what is added
                // to the one found.
                let fixed = matches!(anchoring.bridge_angle, Some((_, false)));
                let angles: Vec<f64> = bridges
                    .iter()
                    .map(|bridge| match anchoring.bridge_angle {
                        Some((set, false)) if anchoring.align_to_model => {
                            let at = bridge.contour.points.first();
                            set + at.map_or(0.0, |&at| turned_at(at))
                        }
                        Some((set, false)) => set,
                        Some((added, true)) => bridge_direction(bridge, &beside) + added,
                        None => bridge_direction(bridge, &beside),
                    })
                    .collect();
                let reach = anchoring.into_solid + anchoring.bridge_extra;
                let mut zones = vec![
                    crate::bridges::Zone {
                        area: &solid,
                        reach,
                        waves: true,
                    },
                    crate::bridges::Zone {
                        area: &sparse,
                        reach: anchoring.into_sparse,
                        waves: true,
                    },
                    crate::bridges::Zone {
                        area: &top,
                        reach,
                        waves: true,
                    },
                ];
                if extra {
                    zones.push(crate::bridges::Zone {
                        area: &bottoms,
                        reach,
                        waves: true,
                    });
                }
                let grown = if fixed {
                    // With one direction for all of an object they grow as
                    // the other surfaces do (`expand_merge_surfaces`).
                    let into: Vec<(&[ExPolygon], Coord)> =
                        zones.iter().map(|zone| (zone.area, zone.reach)).collect();
                    let mut alike: Vec<(f64, Vec<ExPolygon>)> = Vec::new();
                    for (bridge, &angle) in bridges.iter().zip(&angles) {
                        match alike.iter_mut().find(|(other, _)| *other == angle) {
                            Some((_, own)) => own.push(bridge.clone()),
                            None => alike.push((angle, vec![bridge.clone()])),
                        }
                    }
                    (alike.iter())
                        .map(|(angle, own)| Ok((grown(own, &into)?, *angle)))
                        .collect::<Result<Vec<_>, ClipError>>()?
                } else {
                    crate::bridges::expand(&bridges, &angles, &zones, inside, anchoring.closing)?
                };
                for (area, angle) in grown {
                    solid = edge_clip::difference(&solid, &area)?;
                    sparse = edge_clip::difference(&sparse, &area)?;
                    top = edge_clip::difference(&top, &area)?;
                    if extra {
                        bottoms = edge_clip::difference(&bottoms, &area)?;
                    }
                    out.extend(area.into_iter().map(|area| Surface {
                        kind: SurfaceKind::Bridge,
                        area,
                        angle: Some(angle),
                    }));
                }
            }
            // Then what rests on the bed or on support, and last the tops.
            let mut spread = |kind: SurfaceKind,
                              surface: &[ExPolygon],
                              solid: &mut Vec<ExPolygon>,
                              sparse: &mut Vec<ExPolygon>|
             -> Result<(), ClipError> {
                if surface.is_empty() {
                    return Ok(());
                }
                let area = grown(
                    surface,
                    &[
                        (solid, anchoring.into_solid),
                        (sparse, anchoring.into_sparse),
                    ],
                )?;
                *solid = edge_clip::difference(solid, &area)?;
                *sparse = edge_clip::difference(sparse, &area)?;
                out.extend(area.into_iter().map(|area| Surface::new(kind, area)));
                Ok(())
            };
            spread(SurfaceKind::Bottom, &bottoms, &mut solid, &mut sparse)?;
            spread(SurfaceKind::OverSupport, &over, &mut solid, &mut sparse)?;
            spread(SurfaceKind::Top, &top, &mut solid, &mut sparse)?;

            // Sparse fill too small to be worth a pattern is made one
            // with the solid fill it touches, on every layer: left as a
            // piece of its own it would cut that fill in two, and each
            // half be judged by itself for a bridge.
            let (small, large): (Vec<ExPolygon>, Vec<ExPolygon>) =
                sparse.into_iter().partition(small);
            if !small.is_empty() {
                solid.extend(small);
                solid = edge_clip::union_ex(&solid)?;
            }
            out.extend(
                solid
                    .into_iter()
                    .map(|area| Surface::new(SurfaceKind::InternalSolid, area)),
            );
            out.extend(
                layer
                    .iter()
                    .filter(|s| s.kind == SurfaceKind::InternalBridge)
                    .cloned(),
            );
            out.extend(
                large
                    .into_iter()
                    .map(|area| Surface::new(SurfaceKind::Sparse, area)),
            );
            Ok(out)
        })
        .collect()
}

/// How far fill is grown before a bridge's edges are tested against it,
/// so that an edge along it counts as beside it.
pub(crate) const BESIDE: Coord = 2_000;

/// Whether a point, in mm, lies in any of the regions.
fn contains(regions: &[ExPolygon], x: f64, y: f64) -> bool {
    regions.iter().any(|region| {
        let mut inside = false;
        for ring in region.rings() {
            let points = &ring.points;
            for (index, a) in points.iter().enumerate() {
                let b = points[(index + 1) % points.len()];
                let (ax, ay) = (edge_geom::unscaled(a.x), edge_geom::unscaled(a.y));
                let (bx, by) = (edge_geom::unscaled(b.x), edge_geom::unscaled(b.y));
                if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax) {
                    inside = !inside;
                }
            }
        }
        inside
    })
}

/// The direction a bridge's lines should run, in radians from 0 up to π
/// (BridgeDetector.hpp `detect_bridging_direction`). `beside` is the
/// fill around it, which holds a line's end up. Lines run along the
/// edges that have no fill beside them, so that as little line as can be
/// ends in the air; a bridge with fill all round it is crossed the short
/// way.
pub(crate) fn bridge_direction(bridge: &ExPolygon, beside: &[ExPolygon]) -> f64 {
    // The edges with nothing beside them, in pieces of a millimetre or
    // less so that an edge partly held is partly counted.
    let mut floating: Vec<(f64, f64)> = Vec::new();
    for ring in bridge.rings() {
        let points = &ring.points;
        for (index, a) in points.iter().enumerate() {
            let b = points[(index + 1) % points.len()];
            let (ax, ay) = (edge_geom::unscaled(a.x), edge_geom::unscaled(a.y));
            let (dx, dy) = (edge_geom::unscaled(b.x) - ax, edge_geom::unscaled(b.y) - ay);
            let pieces = dx.hypot(dy).ceil().max(1.0) as usize;
            for piece in 0..pieces {
                let middle = (piece as f64 + 0.5) / pieces as f64;
                if !contains(beside, ax + dx * middle, ay + dy * middle) {
                    floating.push((dx / pieces as f64, dy / pieces as f64));
                }
            }
        }
    }
    let direction = match least_ends(&floating) {
        None => short_way(bridge),
        Some((direction, _)) => direction,
    };
    direction
        .1
        .atan2(direction.0)
        .rem_euclid(std::f64::consts::PI)
}

/// The way lines have to run for the fewest of them to end on `floating`,
/// edges with nothing beside them given as steps in mm, and how much of
/// those they then end on, measured across them. None without any.
pub(crate) fn least_ends(floating: &[(f64, f64)]) -> Option<((f64, f64), f64)> {
    if floating.is_empty() {
        return None;
    }
    // Each edge's own direction is tried; the one the edges together
    // run along most wins. Tried in a fixed order, so the choice
    // between equals is always the same.
    let mut tried: std::collections::BTreeMap<i64, (f64, f64)> = std::collections::BTreeMap::new();
    for (dx, dy) in floating {
        let length = dx.hypot(*dy);
        if length > 0.0 {
            let normal = (-dy / length, dx / length);
            let key = (normal.1.atan2(normal.0) * 1000.0).ceil() as i64;
            tried.entry(key).or_insert(normal);
        }
    }
    let mut best = ((1.0, 0.0), f64::MAX);
    for normal in tried.values() {
        let across: f64 = floating
            .iter()
            .map(|(dx, dy)| (dx * normal.0 + dy * normal.1).abs())
            .sum();
        if across < best.1 {
            best = ((normal.1, -normal.0), across);
        }
    }
    Some(best)
}

/// The direction across the narrower way of a region: the lesser of the
/// two axes its area is spread along (PrincipalComponents2D.cpp).
fn short_way(region: &ExPolygon) -> (f64, f64) {
    let Some(origin) = region.contour.points.first().copied() else {
        return (1.0, 0.0);
    };
    let at = |point: &edge_geom::Point2| {
        (
            edge_geom::unscaled(point.x - origin.x),
            edge_geom::unscaled(point.y - origin.y),
        )
    };
    // Area and its first and second moments, ring by ring as fans of
    // triangles; a hole's triangles count against the contour's.
    let (mut area, mut mx, mut my, mut mxx, mut myy, mut mxy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for ring in region.rings() {
        let points = &ring.points;
        if points.len() < 3 {
            continue;
        }
        let (x0, y0) = at(&points[0]);
        for pair in points[1..].windows(2) {
            let ((x1, y1), (x2, y2)) = (at(&pair[0]), at(&pair[1]));
            let a = ((x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)) / 2.0;
            area += a;
            mx += a * (x0 + x1 + x2) / 3.0;
            my += a * (y0 + y1 + y2) / 3.0;
            mxx += a / 6.0 * (x0 * x0 + x1 * x1 + x2 * x2 + x0 * x1 + x1 * x2 + x0 * x2);
            myy += a / 6.0 * (y0 * y0 + y1 * y1 + y2 * y2 + y0 * y1 + y1 * y2 + y0 * y2);
            mxy += a / 12.0
                * (x0 * (2.0 * y0 + y1 + y2)
                    + x1 * (y0 + 2.0 * y1 + y2)
                    + x2 * (y0 + y1 + 2.0 * y2));
        }
    }
    if area <= 0.0 {
        return (1.0, 0.0);
    }
    let (cx, cy) = (mx / area, my / area);
    let (var_x, var_y, cov) = (
        mxx / area - cx * cx,
        myy / area - cy * cy,
        mxy / area - cx * cy,
    );
    if cov.abs() < 1e-9 {
        return if var_y > var_x {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        };
    }
    // The lesser eigenvalue of the spread, and its direction.
    let lesser = 0.5 * (var_x + var_y - ((var_x - var_y).powi(2) + 4.0 * cov * cov).sqrt());
    let (x, y) = ((lesser - var_y) / cov, 1.0);
    let length = x.hypot(y);
    (x / length, y / length)
}

/// What a layer gives the one above it to rest on, taken over every
/// filament printed in it: a filament that starts part of the way up
/// rests on whatever is beneath it, not on its own layer below.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beneath {
    /// The layer's whole area inside the walls.
    pub infill: Vec<ExPolygon>,
    /// The part of it filled solid: everything but sparse fill.
    pub solid: Vec<ExPolygon>,
}

impl Beneath {
    /// Gathers a layer from each filament's surfaces on it and each
    /// filament's area inside the walls.
    pub fn gather<'a>(parts: impl IntoIterator<Item = (&'a [Surface], &'a [ExPolygon])>) -> Self {
        let mut all = Self::default();
        for (surfaces, infill) in parts {
            all.infill.extend(infill.iter().cloned());
            all.solid.extend(
                surfaces
                    .iter()
                    .filter(|s| s.kind != SurfaceKind::Sparse)
                    .map(|s| s.area.clone()),
            );
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon, scaled};

    use super::*;

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<ExPolygon> {
        let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        vec![ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }]
    }

    /// Layers of 0.2 mm, as many as asked.
    fn flat(count: usize) -> Vec<f64> {
        vec![0.2; count]
    }

    fn shells(top_layers: usize, bottom_layers: usize) -> Shells {
        Shells {
            top_layers,
            bottom_layers,
            top_thickness: 0.0,
            bottom_thickness: 0.0,
            sparse_density: 0.2,
            opening: scaled(0.045),
            ensure: Ensure::None,
            solid_width: 0,
            first_solid_width: 0,
            first_outer_width: 0,
            outer_spacing: scaled(0.42),
            outer_width: scaled(0.45),
            second_bridge: None,
            interface: false,
            held_up: false,
            top_growth: None,
            bottom_growth: None,
        }
    }

    /// Classifies with the infill area equal to the whole slice, and
    /// reports each layer as `(kind, area in mm²)` sorted by kind order.
    fn kinds(layers: &[Vec<ExPolygon>], shells: &Shells) -> Vec<Vec<(SurfaceKind, f64)>> {
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        classify(&slices, &slices, &slices, &[], &flat(slices.len()), shells)
            .unwrap()
            .into_iter()
            .map(|surfaces| {
                surfaces
                    .into_iter()
                    .map(|s| (s.kind, s.area.area_mm2().round()))
                    .collect()
            })
            .collect()
    }

    use SurfaceKind::*;

    /// The solid fill in square millimetres, and the pieces of sparse fill,
    /// of each layer, with shells four layers deep under top faces.
    fn backed(
        layers: &[Vec<ExPolygon>],
        fill: &[Vec<ExPolygon>],
        ensure: Ensure,
    ) -> Vec<(f64, usize)> {
        let shells = Shells {
            ensure,
            solid_width: scaled(0.42),
            first_solid_width: scaled(0.5),
            first_outer_width: scaled(0.5),
            outer_width: scaled(0.42),
            ..shells(4, 1)
        };
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let fill: Vec<&[ExPolygon]> = fill.iter().map(Vec::as_slice).collect();
        let found = classify(&slices, &slices, &fill, &[], &flat(slices.len()), &shells).unwrap();
        (found.iter())
            .map(|layer| {
                let of = |kind| layer.iter().filter(move |surface| surface.kind == kind);
                (
                    of(InternalSolid).map(|s| s.area.area_mm2()).sum(),
                    of(Sparse).count(),
                )
            })
            .collect()
    }

    #[test]
    fn a_strip_under_a_leaning_wall_is_backed_as_far_as_asked() {
        // Layers 0 to 5 are 20 mm wide, those over them less by `step`, and
        // the walls take 0.8 mm: of the face on layer 5, a strip `step` less
        // 0.8 mm wide has fill under it.
        let solid = |step: f64, ensure| {
            let wide = (0..6).map(|_| 20.0).chain((0..6).map(|_| 20.0 - step));
            let wide: Vec<f64> = wide.collect();
            let layers: Vec<_> = wide.iter().map(|x| block(0.0, 0.0, *x, 20.0)).collect();
            let fill: Vec<_> = (wide.iter())
                .map(|x| block(0.8, 0.8, x - 0.8, 19.2))
                .collect();
            let found = backed(&layers, &fill, ensure);
            // How wide the solid fill is, under the face and three layers on.
            assert!((found[4].0 - found[2].0).abs() < 0.01, "{found:?}");
            assert!(found[1].0 < 0.01, "{found:?}");
            (found[4].0 / 18.4 * 100.0).round() / 100.0
        };
        // Narrower than six lines, it is widened by three.
        assert_eq!(solid(0.9, Ensure::Moderate), 1.36);
        assert_eq!(solid(1.1, Ensure::Moderate), 1.56);
        assert_eq!(solid(4.0, Ensure::Moderate), 3.2);
        // Two fifths of an outer wall are 0.168 mm.
        assert_eq!(solid(0.9, Ensure::CriticalOnly), 0.0);
        assert_eq!(solid(1.1, Ensure::CriticalOnly), 1.56);
        // Narrower than a whole one it is left out, and than two lines
        // widened by one.
        assert_eq!(solid(1.1, Ensure::None), 0.0);
        assert_eq!(solid(1.5, Ensure::None), 1.12);
        assert_eq!(solid(2.0, Ensure::None), 1.2);
    }

    #[test]
    fn only_a_moderate_shell_goes_on_past_a_layer_without_fill() {
        let layers = vec![block(0.0, 0.0, 20.0, 20.0); 8];
        let mut fill = vec![block(1.0, 1.0, 19.0, 19.0); 8];
        fill[6] = Vec::new();
        for (ensure, solid) in [
            (Ensure::Moderate, 324.0),
            (Ensure::CriticalOnly, 0.0),
            (Ensure::None, 0.0),
        ] {
            let found = backed(&layers, &fill, ensure);
            assert!((found[5].0 - solid).abs() < 0.01, "{ensure:?} {found:?}");
        }
    }

    #[test]
    fn a_shell_leaves_no_thread_of_sparse_fill_beside_it() {
        // The face ends 3 nm short of the edge of the fill under it, which
        // would leave its two halves one piece.
        let mut layers = vec![block(0.0, 0.0, 20.0, 10.0); 4];
        let mut top = block(0.0, 0.0, 8.0, 10.0);
        top.extend(block(12.0, 0.0, 20.0, 10.0));
        top.extend(block(8.0, 9.0, 12.0, 10.0));
        layers.extend(vec![edge_clip::union_ex(&top).unwrap(); 5]);
        let fill = vec![block(0.0, 0.0, 20.0, 9.000_003); 9];
        for ensure in [Ensure::Moderate, Ensure::CriticalOnly, Ensure::None] {
            let found = backed(&layers, &fill, ensure);
            assert_eq!(found[2].1, 2, "{ensure:?} {found:?}");
            assert!((found[2].0 - 36.0).abs() < 0.01, "{ensure:?} {found:?}");
        }
    }

    #[test]
    fn internal_slices_leave_out_the_faces_and_keep_the_walls() {
        // A wide block for two layers with a narrow one on top of it.
        let layers = [
            block(0.0, 0.0, 20.0, 10.0),
            block(0.0, 0.0, 20.0, 10.0),
            block(0.0, 0.0, 10.0, 10.0),
            block(0.0, 0.0, 10.0, 10.0),
        ];
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let area = |layer: &[ExPolygon]| layer.iter().map(ExPolygon::area_mm2).sum::<f64>();
        let found = internal(&slices, &slices, &shells(3, 2), None).unwrap();
        // The first layer is all bottom and the last all top; the second
        // is internal under the narrow block and a top face beside it,
        // and the third whole: nothing is taken off for walls.
        assert!(found[0].is_empty());
        assert!((area(&found[1]) - 100.0).abs() < 0.5);
        assert!((area(&found[2]) - 100.0).abs() < 1e-6);
        assert!(found[3].is_empty());
        // With no shells of either kind there are no faces to leave out.
        let bare = internal(&slices, &slices, &shells(0, 0), None).unwrap();
        assert!((area(&bare[0]) - 200.0).abs() < 1e-6);
        assert!((area(&bare[3]) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn what_lands_on_support_is_a_bottom_and_no_bridge() {
        // A post with a wide cap from the third layer: 20 by 10 mm of it
        // hang over air on its right.
        let mut layers = vec![block(0.0, 0.0, 10.0, 10.0); 2];
        layers.extend(vec![block(0.0, 0.0, 30.0, 10.0); 6]);
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let areas = |landing: Landing, bridgeable: f64, walls: f64, second: bool| {
            let mut asked = shells(3, 2);
            asked.second_bridge = second.then(|| scaled(0.2));
            let landings = vec![landing; layers.len()];
            let over = super::OverSupport {
                layers: &landings,
                bridgeable: scaled(bridgeable),
                walls: scaled(walls),
            };
            let flat = flat(slices.len());
            let found = classify_over(
                &slices,
                &slices,
                &slices,
                &[],
                &flat,
                &asked,
                Some(&over),
                &[],
                None,
                &[],
            );
            let of = |layer: &[Surface], kind| -> f64 {
                (layer.iter().filter(|surface| surface.kind == kind))
                    .map(|surface| surface.area.area_mm2())
                    .sum::<f64>()
                    .round()
            };
            let found = found.unwrap();
            [
                of(&found[2], SurfaceKind::OverSupport),
                of(&found[2], Bridge),
                of(&found[3], Bridge),
            ]
        };
        assert_eq!(areas(Landing::Nowhere, 0.0, 0.0, false), [0.0, 200.0, 0.0]);
        assert_eq!(
            areas(Landing::Everywhere, 0.0, 0.0, false),
            [200.0, 0.0, 0.0]
        );
        // Only some of it held up, or some of it not.
        let half = block(10.0, 0.0, 15.0, 10.0);
        assert_eq!(
            areas(Landing::On(half.clone()), 0.0, 0.0, false),
            [50.0, 150.0, 0.0]
        );
        assert_eq!(
            areas(Landing::Off(half), 0.0, 0.0, false),
            [150.0, 50.0, 0.0]
        );
        // Short enough both ways to go without support, between its walls.
        assert_eq!(
            areas(Landing::Everywhere, 20.5, 0.0, false),
            [0.0, 200.0, 0.0]
        );
        assert_eq!(
            areas(Landing::Everywhere, 19.5, 0.0, false),
            [200.0, 0.0, 0.0]
        );
        assert_eq!(
            areas(Landing::Everywhere, 19.5, 1.0, false),
            [0.0, 200.0, 0.0]
        );
        // The second bridge layer is over what is a bridge alone.
        assert_eq!(areas(Landing::Nowhere, 0.0, 0.0, true)[2], 200.0);
        assert_eq!(areas(Landing::Everywhere, 0.0, 0.0, true)[2], 0.0);
    }

    #[test]
    fn sparse_fill_made_solid_is_one_with_the_shell_beside_it() {
        let of = |kind, area: Vec<ExPolygon>| Surface::new(kind, area[0].clone());
        // A shell 3 mm wide along the fill, a face beside it, and fill apart.
        let mut layer = vec![
            of(InternalSolid, block(0.0, 0.0, 3.0, 20.0)),
            of(Top, block(20.0, 0.0, 25.0, 20.0)),
            of(Sparse, block(3.0, 0.0, 20.0, 20.0)),
            of(Sparse, block(40.0, 0.0, 50.0, 20.0)),
        ];
        make_solid(&mut layer).unwrap();
        let mut found: Vec<(SurfaceKind, f64)> = (layer.iter())
            .map(|surface| (surface.kind, surface.area.area_mm2().round()))
            .collect();
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(
            found,
            [(Top, 100.0), (InternalSolid, 200.0), (InternalSolid, 400.0)]
        );
        // With no shell to meet, only the kind changes.
        let mut layer = vec![of(Sparse, block(0.0, 0.0, 3.0, 20.0))];
        let area = layer[0].area.clone();
        make_solid(&mut layer).unwrap();
        assert_eq!(layer, [Surface::new(InternalSolid, area)]);
    }

    #[test]
    fn a_plain_block_has_shells_at_both_ends_and_sparse_between() {
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 8];
        let found = kinds(&layers, &shells(3, 2));
        let expected = [
            Bottom,
            InternalSolid,
            Sparse,
            Sparse,
            Sparse,
            InternalSolid,
            InternalSolid,
            Top,
        ];
        assert_eq!(found, expected.map(|kind| vec![(kind, 100.0)]));
    }

    #[test]
    fn a_step_exposes_only_the_ledge() {
        // A 20 mm base four layers tall carrying a 10 mm tower.
        let mut layers = vec![block(0.0, 0.0, 20.0, 20.0); 4];
        layers.extend(vec![block(0.0, 0.0, 10.0, 10.0); 4]);
        let found = kinds(&layers, &shells(2, 1));
        // The base's last layer is top on the ledge and sparse under the tower.
        assert_eq!(found[3], [(Top, 300.0), (Sparse, 100.0)]);
        // One layer down the ledge is backed by solid.
        assert_eq!(found[2], [(InternalSolid, 300.0), (Sparse, 100.0)]);
        assert_eq!(found[1], [(Sparse, 400.0)]);
        assert_eq!(found[0], [(Bottom, 400.0)]);
        assert_eq!(found[7], [(Top, 100.0)]);
    }

    #[test]
    fn an_overhang_is_a_bridge_with_solid_above_it() {
        // A 10 mm post that widens to 20 mm at layer 3.
        let mut layers = vec![block(0.0, 0.0, 10.0, 10.0); 3];
        layers.extend(vec![block(0.0, 0.0, 20.0, 10.0); 5]);
        let found = kinds(&layers, &shells(1, 3));
        assert_eq!(found[3], [(Bridge, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[4], [(InternalSolid, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[5], [(InternalSolid, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[6], [(Sparse, 200.0)]);
    }

    #[test]
    fn a_second_layer_of_bridge_moves_the_shell_over_it_up_a_layer() {
        // A 10 mm post that widens to 20 mm at layer 3.
        let mut layers = vec![block(0.0, 0.0, 10.0, 10.0); 3];
        layers.extend(vec![block(0.0, 0.0, 20.0, 10.0); 6]);
        let twice = Shells {
            second_bridge: Some(scaled(0.87)),
            ..shells(1, 3)
        };
        let found = kinds(&layers, &twice);
        // The bridge, a bridge again over it, and the two further solid
        // layers a bottom shell of three has, counted from the second.
        assert_eq!(found[3], [(Bridge, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[4], [(Bridge, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[5], [(InternalSolid, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[6], [(InternalSolid, 100.0), (Sparse, 100.0)]);
        assert_eq!(found[7], [(Sparse, 200.0)]);
        // Without it, as it was: one layer of bridge and two of solid.
        let once = kinds(&layers, &shells(1, 3));
        assert_eq!(once[4], [(InternalSolid, 100.0), (Sparse, 100.0)]);
        assert_eq!(once[6], [(Sparse, 200.0)]);
        // What moves between fill lines without retracting sees the
        // second layer as a face too.
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let area = |layer: &[ExPolygon]| layer.iter().map(ExPolygon::area_mm2).sum::<f64>();
        let inside = internal(&slices, &slices, &twice, None).unwrap();
        assert!((area(&inside[4]) - 100.0).abs() < 1e-6);
        assert!(
            (area(&internal(&slices, &slices, &shells(1, 3), None).unwrap()[4]) - 200.0).abs()
                < 1e-6
        );
    }

    #[test]
    fn density_and_shell_counts_change_what_is_solid() {
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 5];
        let solid = Shells {
            sparse_density: 1.0,
            ..shells(1, 1)
        };
        assert_eq!(kinds(&layers, &solid)[2], [(InternalSolid, 100.0)]);
        let hollow = Shells {
            sparse_density: 0.0,
            ..shells(1, 1)
        };
        // Left empty, but still there for what lies over it.
        assert_eq!(kinds(&layers, &hollow)[2], [(Sparse, 100.0)]);
        // No shell layers: the faces are not treated as surfaces at all.
        let open = kinds(&layers, &shells(0, 0));
        assert_eq!(
            (&open[0], &open[4]),
            (&vec![(Sparse, 100.0)], &vec![(Sparse, 100.0)])
        );
    }

    #[test]
    fn neighbours_are_compared_as_modelled_not_as_printed() {
        // The first layer is printed 0.15 mm smaller all round than modelled.
        let modelled = vec![block(0.0, 0.0, 10.0, 10.0); 4];
        let mut printed = modelled.clone();
        printed[0] = block(0.15, 0.15, 9.85, 9.85);
        fn refs(layers: &[Vec<ExPolygon>]) -> Vec<&[ExPolygon]> {
            layers.iter().map(Vec::as_slice).collect()
        }
        let kinds = |outlines: &[Vec<ExPolygon>]| {
            let found = classify(
                &refs(&printed),
                &refs(outlines),
                &refs(&printed),
                &[],
                &flat(printed.len()),
                &shells(1, 1),
            )
            .unwrap();
            found[1].iter().map(|s| s.kind).collect::<Vec<_>>()
        };
        assert_eq!(kinds(&modelled), [Sparse]);
        // Compared with the shrunken layer, the second would get a bridge ring.
        assert_eq!(kinds(&printed), [Bridge, Sparse]);
    }

    /// A stack whose one side leans in by 0.08 mm a layer: too little for
    /// any layer to show a top face, enough that four layers up the fill
    /// starts a third of a millimetre further in.
    fn leaning(count: usize) -> (Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>) {
        (0..count)
            .map(|layer| {
                let side = 20.0 - 0.08 * layer as f64;
                (
                    block(0.0, 0.0, side, 20.0),
                    block(1.0, 1.0, side - 1.0, 19.0),
                )
            })
            .unzip()
    }

    #[test]
    fn fill_under_the_walls_of_the_layers_above_is_made_solid() {
        let (slices, fills) = leaning(14);
        let slices: Vec<&[ExPolygon]> = slices.iter().map(Vec::as_slice).collect();
        let fills: Vec<&[ExPolygon]> = fills.iter().map(Vec::as_slice).collect();
        let inside = inside_walls(std::slice::from_ref(&fills), slices.len(), &[]).unwrap();
        let solid_on = |shells: &Shells, layer: usize| {
            classify(
                &slices,
                &slices,
                &fills,
                &inside,
                &flat(slices.len()),
                shells,
            )
            .unwrap()[layer]
                .iter()
                .filter(|s| s.kind == SurfaceKind::InternalSolid)
                .map(|s| s.area.area_mm2())
                .sum::<f64>()
        };
        // Layer 4 is clear of the bottom's three layers and the top's five.
        let plain = shells(5, 3);
        assert_eq!(solid_on(&plain, 4), 0.0);
        let ensuring = Shells {
            ensure: Ensure::All(scaled(0.4)),
            ..plain
        };
        // The strip the fill four layers up does not cover, 0.32 mm by
        // 18 mm, and the little it is grown by to meet the fill beside it.
        let strip = solid_on(&ensuring, 4);
        assert!((5.76..8.0).contains(&strip), "{strip}");
        // A layer under the top's shell is solid all over either way.
        assert_eq!(
            solid_on(&ensuring, 10).round(),
            solid_on(&plain, 10).round()
        );
    }

    #[test]
    fn a_face_that_is_its_own_whole_shell_is_held_at_its_edges() {
        // A 20 mm base four layers tall carrying a 10 mm tower: the
        // base's last layer is a ledge round the tower's foot.
        let mut layers = vec![block(0.0, 0.0, 20.0, 20.0); 4];
        layers.extend(vec![block(0.0, 0.0, 10.0, 10.0); 4]);
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let inside = inside_walls(std::slice::from_ref(&slices), slices.len(), &[]).unwrap();
        let solid_under_the_foot = |shells: &Shells| -> f64 {
            classify(&slices, &slices, &slices, &inside, &flat(8), shells).unwrap()[3]
                .iter()
                .filter(|s| s.kind == InternalSolid)
                .map(|s| s.area.area_mm2())
                .sum()
        };
        let ensuring = |top_layers: usize| Shells {
            ensure: Ensure::All(scaled(0.4)),
            ..shells(top_layers, 1)
        };
        // With a top shell of one layer, a strip an outer wall's spacing
        // wide inside the foot, along its two sides on the ledge, and
        // the little the shell is grown by.
        let held = solid_under_the_foot(&ensuring(1));
        assert!((8.4..10.5).contains(&held), "{held} mm²");
        // Not without walls kept thick, nor where the shell has a layer
        // beyond the face.
        assert_eq!(solid_under_the_foot(&shells(1, 1)), 0.0);
        assert_eq!(solid_under_the_foot(&ensuring(2)), 0.0);
    }

    #[test]
    fn faces_a_hair_apart_on_a_slope_make_one_shell() {
        // A slope stepping in 0.25 mm a layer, its outlines as modelled a
        // hundredth of a millimetre wider than printed: each layer's top
        // face is a strip 0.24 mm wide, a hair from the next one's, and
        // too narrow alone for a line of solid fill.
        let count = 12;
        let side = |layer: usize| 20.0 - 0.25 * layer as f64;
        let slices: Vec<Vec<ExPolygon>> = (0..count)
            .map(|layer| block(0.0, 0.0, side(layer), 20.0))
            .collect();
        let outlines: Vec<Vec<ExPolygon>> = (0..count)
            .map(|layer| block(0.0, 0.0, side(layer) + 0.01, 20.0))
            .collect();
        let slices: Vec<&[ExPolygon]> = slices.iter().map(Vec::as_slice).collect();
        let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
        // The fill of every layer taken to cover the whole slope, so that
        // the shell is the faces' alone.
        let inside = vec![block(0.0, 0.0, 20.0, 20.0); count];
        let ensuring = Shells {
            ensure: Ensure::All(scaled(0.4)),
            ..shells(5, 1)
        };
        let found = classify(
            &slices,
            &outlines,
            &slices,
            &inside,
            &flat(count),
            &ensuring,
        )
        .unwrap();
        // Under four layers' faces, a band about a millimetre wide.
        let solid: f64 = found[4]
            .iter()
            .filter(|s| s.kind == InternalSolid)
            .map(|s| s.area.area_mm2())
            .sum();
        assert!((18.0..24.0).contains(&solid), "{solid} mm²");
    }

    #[test]
    fn a_strip_too_narrow_for_a_line_is_not_made_solid() {
        // Leaning by a quarter as much, the strip is 0.08 mm wide.
        let layers: Vec<(Vec<ExPolygon>, Vec<ExPolygon>)> = (0..14)
            .map(|layer| {
                let side = 20.0 - 0.02 * layer as f64;
                (
                    block(0.0, 0.0, side, 20.0),
                    block(1.0, 1.0, side - 1.0, 19.0),
                )
            })
            .collect();
        let slices: Vec<&[ExPolygon]> = layers.iter().map(|l| l.0.as_slice()).collect();
        let fills: Vec<&[ExPolygon]> = layers.iter().map(|l| l.1.as_slice()).collect();
        let inside = inside_walls(std::slice::from_ref(&fills), slices.len(), &[]).unwrap();
        let ensuring = Shells {
            ensure: Ensure::All(scaled(0.4)),
            ..shells(5, 3)
        };
        let found = classify(
            &slices,
            &slices,
            &fills,
            &inside,
            &flat(slices.len()),
            &ensuring,
        )
        .unwrap();
        assert!(found[4].iter().all(|s| s.kind == SurfaceKind::Sparse));
    }

    #[test]
    fn walls_between_filaments_are_not_taken_for_the_shell() {
        // Two filaments side by side, each with fill a millimetre inside
        // its own half, so a two millimetre band between them has none.
        let whole = block(0.0, 0.0, 20.0, 20.0);
        let (left, right) = (block(1.0, 1.0, 9.0, 19.0), block(11.0, 1.0, 19.0, 19.0));
        let by_filament = [vec![left.as_slice()], vec![right.as_slice()]];
        let area = |regions: &[ExPolygon]| regions.iter().map(ExPolygon::area_mm2).sum::<f64>();
        let apart = inside_walls(&by_filament, 1, &[]).unwrap();
        assert_eq!(area(&apart[0]).round(), 288.0);
        // One set of walls a millimetre deep around the whole layer has
        // the band inside it.
        let walls = WallsAround {
            depth: 1e6,
            spacing: scaled(0.4),
        };
        let together = inside_walls(
            &by_filament,
            1,
            &[Walled {
                walls: &[walls],
                islands: std::slice::from_ref(&whole),
            }],
        )
        .unwrap();
        assert_eq!(area(&together[0]).round(), 324.0);
        // Each layer has walls as deep as its own height makes them, and
        // the layers after the last named are like it.
        let deeper = WallsAround {
            depth: 2e6,
            ..walls
        };
        let islands = vec![whole.clone(); 3];
        let by_layer = Walled {
            walls: &[walls, deeper],
            islands: &islands,
        };
        let inside = inside_walls(&[vec![&[][..]; 3]], 3, &[by_layer]).unwrap();
        let areas: Vec<f64> = inside.iter().map(|own| area(own).round()).collect();
        assert_eq!(areas, [324.0, 256.0, 256.0]);
    }

    /// Two objects in one filament, the left only on every second layer, as
    /// where a mix is painted. Its shell ends where a layer has nothing of
    /// it, whatever the right one's does.
    #[test]
    fn an_objects_shell_ends_whatever_the_next_one_has() {
        let (left, right) = (block(0.0, 0.0, 10.0, 10.0), block(30.0, 0.0, 40.0, 10.0));
        let both = [left.clone(), right.clone()].concat();
        let own: Vec<Vec<ExPolygon>> = (0..9)
            .map(|layer| {
                if layer % 2 == 0 {
                    both.clone()
                } else {
                    right.clone()
                }
            })
            .collect();
        let slices: Vec<&[ExPolygon]> = own.iter().map(Vec::as_slice).collect();
        let outlines = vec![both.as_slice(); 9];
        let asked = Shells {
            ensure: Ensure::CriticalOnly,
            ..shells(5, 1)
        };
        let object_of = |at: Point2| usize::from(at.x > scaled(20.0));
        let found = classify_over(
            &slices,
            &outlines,
            &slices,
            &[],
            &flat(9),
            &asked,
            None,
            &[],
            Some(&object_of),
            &[],
        )
        .unwrap();
        for (layer, surfaces) in found.iter().enumerate().skip(1) {
            let solid = |object: usize| {
                (surfaces.iter())
                    .filter(|surface| object_of(surface.area.contour.points[0]) == object)
                    .any(|surface| surface.kind != SurfaceKind::Sparse)
            };
            assert_eq!([solid(0), solid(1)], [layer == 8, layer >= 4], "{layer}");
        }
    }

    #[test]
    fn a_one_layer_sheet_is_a_bottom() {
        let found = kinds(&[block(0.0, 0.0, 10.0, 10.0)], &shells(4, 3));
        assert_eq!(found, [vec![(Bottom, 100.0)]]);
        // Without bottom shells it is the top it also is. The reference has
        // lost that by then, and can lay sparse fill in plain view
        // (PrintObject.cpp `detect_surfaces_type`).
        let found = kinds(&[block(0.0, 0.0, 10.0, 10.0)], &shells(4, 0));
        assert_eq!(found, [vec![(Top, 100.0)]]);
    }

    /// `kinds` for layers of the heights given.
    fn kinds_at(
        layers: &[Vec<ExPolygon>],
        heights: &[f64],
        shells: &Shells,
    ) -> Vec<Vec<(SurfaceKind, f64)>> {
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        classify(&slices, &slices, &slices, &[], heights, shells)
            .unwrap()
            .into_iter()
            .map(|surfaces| {
                surfaces
                    .into_iter()
                    .map(|s| (s.kind, s.area.area_mm2().round()))
                    .collect()
            })
            .collect()
    }

    /// Shells of the counts given that are to measure `top` and `bottom`
    /// mm at the least.
    fn thick(top_layers: usize, bottom_layers: usize, top: f64, bottom: f64) -> Shells {
        Shells {
            top_thickness: top,
            bottom_thickness: bottom,
            ..shells(top_layers, bottom_layers)
        }
    }

    /// The layers with solid shell of `area` mm² on them.
    fn solid(found: &[Vec<(SurfaceKind, f64)>], area: f64) -> Vec<usize> {
        (0..found.len())
            .filter(|layer| found[*layer].contains(&(InternalSolid, area)))
            .collect()
    }

    #[test]
    fn layers_are_added_until_a_top_shell_is_as_thick_as_asked() {
        // Thirty layers of 0.16 mm: the top is layer 29.
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 30];
        let heights = vec![0.16; 30];
        // Six layers, the top among them, and one over the bed.
        let counted = kinds_at(&layers, &heights, &shells(6, 1));
        assert_eq!(solid(&counted, 100.0), [24, 25, 26, 27, 28]);
        assert_eq!(counted[29], [(Top, 100.0)]);
        // Six make 0.96 mm, short of 1 mm: a seventh is made solid.
        let asked = kinds_at(&layers, &heights, &thick(6, 1, 1.0, 0.0));
        assert_eq!(solid(&asked, 100.0), [23, 24, 25, 26, 27, 28]);
        assert_eq!(asked[22], [(Sparse, 100.0)]);
        assert_eq!(asked[29], [(Top, 100.0)]);
        // And as many as it takes: thirteen of 0.16 mm for 2 mm.
        let deep = kinds_at(&layers, &heights, &thick(6, 1, 2.0, 0.0));
        assert_eq!(solid(&deep, 100.0), (17..29).collect::<Vec<_>>());
        // A bottom shell's thickness is nothing to a top shell.
        let other = kinds_at(&layers, &heights, &thick(6, 1, 0.0, 0.1));
        assert_eq!(other, counted);
    }

    #[test]
    fn a_shell_already_as_thick_as_asked_is_as_counted() {
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 30];
        let counted = kinds_at(&layers, &[0.2; 30], &shells(5, 3));
        // Five layers of 0.2 mm are the 1 mm asked, to the last digit or
        // not: heights are compared as the reference compares them.
        for (top, bottom) in [(1.0, 0.6), (1.0, 0.0), (0.3, 0.3), (0.0, 0.0)] {
            let asked = kinds_at(&layers, &[0.2; 30], &thick(5, 3, top, bottom));
            assert_eq!(asked, counted, "{top} and {bottom} mm");
        }
        // 0.96 mm of six layers of 0.16 mm likewise.
        assert_eq!(
            kinds_at(&layers, &[0.16; 30], &thick(6, 1, 0.96, 0.0)),
            kinds_at(&layers, &[0.16; 30], &shells(6, 1))
        );
    }

    #[test]
    fn layers_are_added_until_a_bottom_shell_is_as_thick_as_asked() {
        // A first layer of 0.25 mm and the rest of 0.12 mm.
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 30];
        let mut heights = vec![0.12; 30];
        heights[0] = 0.25;
        let counted = kinds_at(&layers, &heights, &shells(1, 3));
        assert_eq!(solid(&counted, 100.0), [1, 2]);
        // Layer 5 starts at 0.73 mm, under the 0.8 mm asked, and layer 6
        // at 0.85 mm.
        let asked = kinds_at(&layers, &heights, &thick(1, 3, 0.0, 0.8));
        assert_eq!(solid(&asked, 100.0), [1, 2, 3, 4, 5]);
        assert_eq!(asked[0], [(Bottom, 100.0)]);
        assert_eq!(asked[6], [(Sparse, 100.0)]);
    }

    #[test]
    fn a_shell_is_measured_in_the_layers_as_they_lie() {
        // Twenty layers of 0.2 mm, the last five made 0.19 mm.
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 20];
        let mut heights = vec![0.2; 20];
        let asked = thick(5, 1, 1.0, 0.0);
        assert_eq!(
            solid(&kinds_at(&layers, &heights, &asked), 100.0),
            [15, 16, 17, 18]
        );
        heights[15..].fill(0.19);
        // The five now make 0.95 mm: a sixth is made solid under them.
        assert_eq!(
            solid(&kinds_at(&layers, &heights, &asked), 100.0),
            [14, 15, 16, 17, 18]
        );
        // Made thicker, they need no more than they were.
        heights[15..].fill(0.21);
        assert_eq!(
            solid(&kinds_at(&layers, &heights, &asked), 100.0),
            [15, 16, 17, 18]
        );
    }

    #[test]
    fn no_shell_layers_is_no_shell_whatever_its_thickness() {
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 12];
        let heights = [0.16; 12];
        let none = kinds_at(&layers, &heights, &shells(0, 0));
        assert_eq!(kinds_at(&layers, &heights, &thick(0, 0, 1.0, 1.0)), none);
        assert!(solid(&none, 100.0).is_empty());
        // One kind without the other.
        let bottom_only = kinds_at(&layers, &heights, &thick(0, 2, 1.0, 0.0));
        assert_eq!(bottom_only, kinds_at(&layers, &heights, &shells(0, 2)));
        assert_eq!(solid(&bottom_only, 100.0), [1]);
    }

    #[test]
    fn a_ledge_and_an_overhang_get_shells_as_thick_as_asked() {
        // A 20 mm base ten layers tall carrying a 10 mm tower, in layers
        // of 0.16 mm: the ledge is the top of layer 9.
        let mut layers = vec![block(0.0, 0.0, 20.0, 20.0); 10];
        layers.extend(vec![block(0.0, 0.0, 10.0, 10.0); 10]);
        let found = kinds_at(&layers, &[0.16; 20], &thick(3, 1, 1.0, 0.0));
        // Three layers by the count; six under the ledge make 0.96 mm.
        assert_eq!(solid(&found, 300.0), [3, 4, 5, 6, 7, 8]);
        assert!(found[9].contains(&(Top, 300.0)));
        assert_eq!(found[2], [(Sparse, 400.0)]);

        // A 10 mm post that widens to 30 mm at layer 4, in layers of
        // 0.12 mm: over the bridge, the layers that start within 0.8 mm
        // of where it does. The shell over the bed is as deep, and ends
        // two layers into the wide part.
        let mut layers = vec![block(0.0, 0.0, 10.0, 10.0); 4];
        layers.extend(vec![block(0.0, 0.0, 30.0, 10.0); 12]);
        let over_bridge = |found: &[Vec<(SurfaceKind, f64)>]| -> Vec<usize> {
            (0..found.len())
                .filter(|layer| {
                    let solid: f64 = found[*layer]
                        .iter()
                        .filter(|(kind, _)| *kind == InternalSolid)
                        .map(|(_, area)| area)
                        .sum();
                    solid >= 200.0
                })
                .collect()
        };
        let found = kinds_at(&layers, &[0.12; 16], &thick(1, 3, 0.0, 0.8));
        assert!(found[4].contains(&(Bridge, 200.0)));
        assert_eq!(over_bridge(&found), [5, 6, 7, 8, 9, 10]);
        // Beside the bridge and below it, the shell over the bed alone.
        assert_eq!(solid(&found, 100.0), [1, 2, 3, 4]);
        let counted = kinds_at(&layers, &[0.12; 16], &shells(1, 3));
        assert_eq!(over_bridge(&counted), [5, 6]);
    }

    #[test]
    fn walls_kept_thick_go_by_the_same_shell() {
        // With `ensure` the fill of every layer within a shell is looked
        // at, and that is as many layers as the thickness takes too.
        let layers = vec![block(0.0, 0.0, 10.0, 10.0); 30];
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let solid_layers = |shells: &Shells| -> Vec<usize> {
            let ensuring = Shells {
                ensure: Ensure::All(scaled(0.4)),
                ..*shells
            };
            let found = classify(&slices, &slices, &slices, &layers, &[0.16; 30], &ensuring);
            (0..30)
                .filter(|layer| {
                    found.as_ref().unwrap()[*layer]
                        .iter()
                        .any(|s| s.kind == InternalSolid)
                })
                .collect()
        };
        assert_eq!(solid_layers(&shells(6, 1)), [24, 25, 26, 27, 28]);
        assert_eq!(
            solid_layers(&thick(6, 1, 1.0, 0.0)),
            [23, 24, 25, 26, 27, 28]
        );
    }

    #[test]
    fn the_depth_of_a_shell_behind_a_face() {
        let heights = [0.16; 30];
        let (top, bottom) = shell_depths(&heights, (6, 4), (1.0, 0.0));
        // Seven layers under a top, as far as there are that many.
        assert_eq!(top[29], 7);
        assert_eq!(top[10], 7);
        assert_eq!(top[3], 4);
        assert_eq!(top[0], 1);
        // Four over a bottom, by the count alone.
        assert_eq!(bottom[0], 4);
        assert_eq!(bottom[28], 2);
        let (top, bottom) = shell_depths(&heights, (6, 0), (0.0, 1.0));
        assert_eq!(top[29], 6);
        assert!(bottom.iter().all(|depth| *depth == 0));
    }

    fn anchoring() -> Anchoring {
        Anchoring {
            into_sparse: scaled(0.4),
            into_solid: scaled(1.4),
            bridge_extra: 0,
            closing: scaled(0.15),
            minimum_sparse_area: 15.0,
            bridge_angle: None,
            align_to_model: false,
        }
    }

    /// Classifies a stack of layers and anchors what faces outward.
    fn anchored(layers: &[Vec<ExPolygon>], shells: &Shells) -> Vec<Vec<Surface>> {
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let surfaces =
            classify(&slices, &slices, &slices, &[], &flat(slices.len()), shells).unwrap();
        anchor(&surfaces, None, &[], &[anchoring()], &|_| 0.0).unwrap()
    }

    fn area_of(surfaces: &[Surface], kind: SurfaceKind) -> f64 {
        surfaces
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| s.area.area_mm2())
            .sum()
    }

    #[test]
    fn a_small_sparse_patch_joins_the_solid_fill_it_touches() {
        // Solid either side of a 2 x 5 mm strip of sparse fill, 10 mm²,
        // on a layer with no top, bottom or bridge: one piece of 60 mm².
        let of = |kind, x0, x1| Surface::new(kind, block(x0, 0.0, x1, 5.0).remove(0));
        let layer = |x1| {
            vec![
                of(InternalSolid, 0.0, 5.0),
                of(InternalSolid, x1, 12.0),
                of(Sparse, 5.0, x1),
            ]
        };
        let kinds = |layer: Vec<Surface>, least: f64| -> Vec<(SurfaceKind, f64)> {
            let anchoring = Anchoring {
                minimum_sparse_area: least,
                ..anchoring()
            };
            let found = anchor(&[layer], None, &[], &[anchoring], &|_| 0.0)
                .unwrap()
                .remove(0);
            found
                .iter()
                .map(|s| (s.kind, s.area.area_mm2().round()))
                .collect()
        };
        assert_eq!(kinds(layer(7.0), 15.0), [(InternalSolid, 60.0)]);
        // 15 mm² is still small, as in the reference; 20 is not.
        assert_eq!(kinds(layer(8.0), 15.0), [(InternalSolid, 60.0)]);
        assert_eq!(
            kinds(layer(9.0), 15.0),
            [(InternalSolid, 25.0), (InternalSolid, 15.0), (Sparse, 20.0)]
        );
        // With no least size, as where the inside is left empty, it stays.
        assert_eq!(kinds(layer(7.0), 0.0).len(), 3);
    }

    #[test]
    fn a_bridge_runs_from_one_support_to_the_other_and_onto_both() {
        // Two posts 20 mm apart along x, and a deck across them.
        let posts: Vec<ExPolygon> =
            [block(0.0, 0.0, 10.0, 10.0), block(30.0, 0.0, 40.0, 10.0)].concat();
        let mut layers = vec![posts; 3];
        layers.extend(vec![block(0.0, 0.0, 40.0, 10.0); 5]);
        let found = anchored(&layers, &shells(1, 1));
        let deck = &found[3];
        let bridges: Vec<&Surface> = deck.iter().filter(|s| s.kind == Bridge).collect();
        let [bridge] = bridges.as_slice() else {
            panic!("expected one bridge, got {}", bridges.len())
        };
        // Along x: its free edges are the deck's two long sides.
        let angle = bridge.angle.unwrap();
        assert!(
            angle.abs() < 1e-6 || (angle - std::f64::consts::PI).abs() < 1e-6,
            "{angle}"
        );
        // The 20 x 10 mm gap, and 0.4 mm onto the fill over each post.
        let area = bridge.area.area_mm2();
        assert!(
            (area - (200.0 + 2.0 * 0.4 * 10.0)).abs() < 0.5,
            "{area} mm²"
        );
        // What it gained, the fill beside it lost: the layer is still covered once.
        let total: f64 = deck.iter().map(|s| s.area.area_mm2()).sum();
        assert!((total - 400.0).abs() < 1e-3, "{total}");

        // Turned a quarter, the same deck is bridged along y.
        let posts: Vec<ExPolygon> =
            [block(0.0, 0.0, 10.0, 10.0), block(0.0, 30.0, 10.0, 40.0)].concat();
        let mut layers = vec![posts; 3];
        layers.extend(vec![block(0.0, 0.0, 10.0, 40.0); 5]);
        let found = anchored(&layers, &shells(1, 1));
        let bridge = found[3].iter().find(|s| s.kind == Bridge).unwrap();
        assert!((bridge.angle.unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn a_bridge_reaches_further_onto_solid_fill_by_the_extra_set() {
        // Two posts 20 mm apart and a deck three layers thick across
        // them, all of it within the top's shell: over the posts the
        // deck's first layer is solid fill.
        let posts: Vec<ExPolygon> =
            [block(0.0, 0.0, 10.0, 10.0), block(30.0, 0.0, 40.0, 10.0)].concat();
        let mut layers = vec![posts; 3];
        layers.extend(vec![block(0.0, 0.0, 40.0, 10.0); 3]);
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let surfaces = classify(
            &slices,
            &slices,
            &slices,
            &[],
            &flat(slices.len()),
            &shells(4, 1),
        )
        .unwrap();
        assert_eq!(area_of(&surfaces[3], InternalSolid).round(), 200.0);
        let grown = |extra: f64| {
            let anchoring = Anchoring {
                bridge_extra: scaled(extra),
                ..anchoring()
            };
            anchor(&surfaces, None, &[], &[anchoring], &|_| 0.0)
                .unwrap()
                .swap_remove(3)
        };
        // With none, the gap and 1.4 mm onto the fill over each post.
        let plain = grown(0.0);
        assert!((area_of(&plain, Bridge) - 228.0).abs() < 0.5);
        // With 2 mm, that much further onto each, and the solid fill
        // gives up what the bridge gains.
        let further = grown(2.0);
        let bridges: Vec<&Surface> = further.iter().filter(|s| s.kind == Bridge).collect();
        let [bridge] = bridges.as_slice() else {
            panic!("expected one bridge, got {}", bridges.len())
        };
        assert!(
            (bridge.area.area_mm2() - 268.0).abs() < 0.5,
            "{}",
            bridge.area.area_mm2()
        );
        assert!((area_of(&further, InternalSolid) - 132.0).abs() < 0.5);
        let total: f64 = further.iter().map(|s| s.area.area_mm2()).sum();
        assert!((total - 400.0).abs() < 1e-3, "{total}");
        // Still laid from one post to the other.
        let angle = bridge.angle.unwrap();
        assert!(
            angle.abs() < 1e-6 || (angle - std::f64::consts::PI).abs() < 1e-6,
            "{angle}"
        );
        // With more than the posts are wide the whole layer is bridge.
        let all = grown(50.0);
        assert!((area_of(&all, Bridge) - 400.0).abs() < 1e-3);
        assert_eq!(area_of(&all, InternalSolid), 0.0);
        // Sparse fill beside a bridge is reached no further: the same
        // deck with no shell over the posts.
        let surfaces = classify(
            &slices,
            &slices,
            &slices,
            &[],
            &flat(slices.len()),
            &shells(1, 1),
        )
        .unwrap();
        let onto_sparse = |extra: f64| {
            let anchoring = Anchoring {
                bridge_extra: scaled(extra),
                ..anchoring()
            };
            area_of(
                &anchor(&surfaces, None, &[], &[anchoring], &|_| 0.0).unwrap()[3],
                Bridge,
            )
        };
        assert!((onto_sparse(2.0) - onto_sparse(0.0)).abs() < 1e-3);
    }

    #[test]
    fn with_extra_reach_a_bridge_grows_into_a_bottom_beside_it() {
        // A bridge and a bottom surface side by side on one layer.
        let layer = vec![
            Surface::new(Bridge, block(0.0, 0.0, 10.0, 10.0).remove(0)),
            Surface::new(Bottom, block(10.0, 0.0, 20.0, 10.0).remove(0)),
        ];
        let grown = |extra: f64| {
            let anchoring = Anchoring {
                bridge_extra: scaled(extra),
                ..anchoring()
            };
            anchor(
                std::slice::from_ref(&layer),
                None,
                &[],
                &[anchoring],
                &|_| 0.0,
            )
            .unwrap()
            .remove(0)
        };
        // With none, each keeps its own.
        let plain = grown(0.0);
        assert_eq!(
            (area_of(&plain, Bridge), area_of(&plain, Bottom)),
            (100.0, 100.0)
        );
        // With 1 mm the bridge takes 1.4 + 1 mm of the bottom.
        let further = grown(1.0);
        assert!((area_of(&further, Bridge) - 124.0).abs() < 0.05);
        assert!((area_of(&further, Bottom) - 76.0).abs() < 0.05);
    }

    #[test]
    fn a_bridge_with_support_all_round_goes_the_short_way() {
        // A plate over a pocket 8 mm wide in x and 14 mm long in y.
        let mut pocket = block(6.0, 3.0, 14.0, 17.0).remove(0).contour;
        pocket.points.reverse();
        let mut ring = block(0.0, 0.0, 20.0, 20.0);
        ring[0].holes.push(pocket);
        let mut layers = vec![ring; 3];
        layers.extend(vec![block(0.0, 0.0, 20.0, 20.0); 5]);
        let found = anchored(&layers, &shells(1, 1));
        let bridge = found[3].iter().find(|s| s.kind == Bridge).unwrap();
        let angle = bridge.angle.unwrap();
        assert!(
            angle.abs() < 1e-6 || (angle - std::f64::consts::PI).abs() < 1e-6,
            "{angle}"
        );
        // It reaches onto the fill round the pocket on every side.
        let area = bridge.area.area_mm2();
        assert!(
            area > 8.0 * 14.0 + 15.0 && area < 8.0 * 14.0 + 20.0,
            "{area} mm²"
        );
    }

    #[test]
    fn a_direction_set_for_bridges_is_theirs_or_is_added() {
        // A pocket closed over, which is bridged the short way, along x.
        let mut pocket = block(6.0, 3.0, 14.0, 17.0).remove(0).contour;
        pocket.points.reverse();
        let mut ring = block(0.0, 0.0, 20.0, 20.0);
        ring[0].holes.push(pocket);
        let mut layers = vec![ring; 3];
        layers.extend(vec![block(0.0, 0.0, 20.0, 20.0); 5]);
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let (shells, flat) = (shells(1, 1), flat(slices.len()));
        let surfaces = classify(&slices, &slices, &slices, &[], &flat, &shells).unwrap();
        let bridge = |bridge_angle, align_to_model| {
            let how = Anchoring {
                bridge_angle,
                align_to_model,
                ..anchoring()
            };
            let found = anchor(&surfaces, None, &[], &[how], &|_| 0.25).unwrap();
            let bridge = found[3].iter().find(|s| s.kind == Bridge).unwrap();
            let angle = bridge.angle.unwrap().rem_euclid(std::f64::consts::PI);
            (angle, bridge.area.area_mm2())
        };
        let is = |angle: f64, wanted: f64| assert!((angle - wanted).abs() < 1e-6, "{angle}");
        let own = bridge(None, false).0 % std::f64::consts::PI;
        is(bridge(Some((0.5, false)), false).0, 0.5);
        is(bridge(Some((0.5, true)), false).0, own + 0.5);
        // With the model: the one set, but not one that is added to what
        // the part itself asks for.
        is(bridge(Some((0.5, false)), true).0, 0.75);
        is(bridge(Some((0.5, true)), true).0, own + 0.5);
        // It covers as much either way.
        assert!((bridge(Some((0.5, false)), false).1 - bridge(None, false).1).abs() < 0.5);
    }

    #[test]
    fn a_top_does_not_reach_across_a_wall_into_fill_it_does_not_touch() {
        // A strip of top fill, then a wall 0.5 mm wide with nothing to
        // fill under it, then solid fill: the strip's walls go round the
        // fill and not the top, as `only_one_wall_top` leaves them.
        let layer = vec![
            Surface::new(Top, block(0.0, 0.0, 3.0, 10.0).remove(0)),
            Surface::new(InternalSolid, block(3.5, 0.0, 13.5, 10.0).remove(0)),
        ];
        let found = anchor(
            std::slice::from_ref(&layer),
            None,
            &[],
            &[anchoring()],
            &|_| 0.0,
        )
        .unwrap()
        .remove(0);
        assert!((area_of(&found, Top) - 30.0).abs() < 1e-6);
        assert!((area_of(&found, InternalSolid) - 100.0).abs() < 1e-6);
        // Touching the fill, it reaches 1.4 mm into it.
        let layer = vec![
            Surface::new(Top, block(0.0, 0.0, 3.0, 10.0).remove(0)),
            Surface::new(InternalSolid, block(3.0, 0.0, 13.0, 10.0).remove(0)),
        ];
        let found = anchor(
            std::slice::from_ref(&layer),
            None,
            &[],
            &[anchoring()],
            &|_| 0.0,
        )
        .unwrap()
        .remove(0);
        assert!((area_of(&found, Top) - 44.0).abs() < 0.05);
        assert!((area_of(&found, InternalSolid) - 86.0).abs() < 0.05);
        // The same fill in two pieces that touch is one to grow into.
        let layer = vec![
            Surface::new(Top, block(0.0, 0.0, 3.0, 10.0).remove(0)),
            Surface::new(InternalSolid, block(3.0, 0.0, 3.5, 10.0).remove(0)),
            Surface::new(InternalSolid, block(3.5, 0.0, 13.0, 10.0).remove(0)),
        ];
        let found = anchor(
            std::slice::from_ref(&layer),
            None,
            &[],
            &[anchoring()],
            &|_| 0.0,
        )
        .unwrap()
        .remove(0);
        assert!((area_of(&found, Top) - 44.0).abs() < 0.05);
    }

    #[test]
    fn a_grown_top_closes_gaps_inside_the_walls_and_none_across_them() {
        let area = |inside: Option<&[&[ExPolygon]]>, tops: &[ExPolygon]| {
            let layer: Vec<Surface> = tops
                .iter()
                .map(|area| Surface::new(Top, area.clone()))
                .collect();
            let found = anchor(
                std::slice::from_ref(&layer),
                inside,
                &[],
                &[anchoring()],
                &|_| 0.0,
            )
            .unwrap();
            area_of(&found[0], Top)
        };
        let tops = [
            block(0.0, 0.0, 3.0, 10.0).remove(0),
            block(3.2, 0.0, 6.0, 10.0).remove(0),
        ];
        // 0.2 mm apart, with fill between them that is no surface's (the
        // shell's own tidying leaves such slivers): the tops take it.
        let whole = block(0.0, 0.0, 6.0, 10.0);
        assert!((area(Some(&[&whole]), &tops) - 60.0).abs() < 0.01);
        // With a wall there, it stays bare.
        assert!((area(Some(&[&tops]), &tops) - 58.0).abs() < 0.01);
        // Of several regions, the sliver may be in none's fill.
        assert!((area(None, &tops) - 60.0).abs() < 0.01);
    }

    #[test]
    fn a_bridge_does_not_reach_across_a_wall_into_fill_it_does_not_touch() {
        // A bridge with solid fill on its right, and more solid fill
        // beyond a wall 0.5 mm wide on its left.
        let layer = vec![
            Surface::new(InternalSolid, block(-10.5, 0.0, -0.5, 10.0).remove(0)),
            Surface::new(Bridge, block(0.0, 0.0, 10.0, 10.0).remove(0)),
            Surface::new(InternalSolid, block(10.0, 0.0, 20.0, 10.0).remove(0)),
        ];
        let found = anchor(
            std::slice::from_ref(&layer),
            None,
            &[],
            &[anchoring()],
            &|_| 0.0,
        )
        .unwrap()
        .remove(0);
        // 1.4 mm onto the fill it touches, none onto the other.
        assert!((area_of(&found, Bridge) - 114.0).abs() < 0.05);
        assert!((area_of(&found, InternalSolid) - 186.0).abs() < 0.05);
    }

    #[test]
    fn tops_and_bottoms_reach_into_the_fill_beside_them() {
        // A 20 mm base carrying a 10 mm tower: the base's top is a ring
        // round the sparse fill under the tower, and gains from it.
        let mut layers = vec![block(0.0, 0.0, 20.0, 20.0); 4];
        layers.extend(vec![block(5.0, 5.0, 15.0, 15.0); 4]);
        let found = anchored(&layers, &shells(2, 1));
        let top = area_of(&found[3], Top);
        assert!(
            (top - (300.0 + 4.0 * 10.0 * 0.4 - 4.0 * 0.16)).abs() < 0.5,
            "{top} mm²"
        );
        assert!((area_of(&found[3], Sparse) - (100.0 - 4.0 * 10.0 * 0.4 + 4.0 * 0.16)).abs() < 0.5);
        // A layer with nothing facing outward is left as it was.
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let before = classify(
            &slices,
            &slices,
            &slices,
            &[],
            &flat(slices.len()),
            &shells(2, 1),
        )
        .unwrap();
        assert_eq!(found[1], before[1]);
        // A sparse area left too small to be worth a pattern goes solid.
        let mut layers = vec![block(0.0, 0.0, 20.0, 20.0); 4];
        layers.extend(vec![block(8.0, 8.0, 12.0, 12.2); 4]);
        let found = anchored(&layers, &shells(2, 1));
        assert_eq!(area_of(&found[3], Sparse), 0.0);
    }

    /// Faces of one share with the whole layer's outline around it.
    fn share_faces(
        own: &[Vec<ExPolygon>],
        whole: &[Vec<ExPolygon>],
        shells: &Shells,
    ) -> Vec<(f64, f64)> {
        let own: Vec<&[ExPolygon]> = own.iter().map(Vec::as_slice).collect();
        let whole: Vec<&[ExPolygon]> = whole.iter().map(Vec::as_slice).collect();
        faces(&own, &whole, shells)
            .unwrap()
            .iter()
            .map(|(top, bottom)| {
                let area =
                    |face: &[ExPolygon]| face.iter().map(ExPolygon::area_mm2).sum::<f64>().round();
                (area(top), area(bottom))
            })
            .collect()
    }

    #[test]
    fn a_surface_is_grown_under_what_rises_from_it_and_over_what_holds_it() {
        use crate::{Growth, GrowthDirection};
        // Two 20 mm blocks 1 mm apart; an 8 mm post joins the first one's
        // two storeys, and the second is as tall as both.
        let plate = |y: f64| {
            let mut layer = block(0.0, y, 20.0, y + 20.0);
            layer.extend(block(21.0, y, 41.0, y + 20.0));
            layer
        };
        let mut post = block(6.0, 6.0, 14.0, 14.0);
        post.extend(block(21.0, 0.0, 41.0, 20.0));
        let layers = vec![plate(0.0), plate(0.0), post, plate(0.0), plate(0.0)];
        let growth = |direction, margin: f64| {
            Some(Growth {
                distance: scaled(2.0),
                direction,
                margin: scaled(margin),
                walls: [scaled(1.0); 2],
                least: [scaled(0.4); 2],
            })
        };
        let found = |direction, margin| {
            let shells = Shells {
                top_growth: growth(direction, margin),
                bottom_growth: growth(direction, margin),
                ..shells(1, 1)
            };
            let faces = share_faces(&layers, &layers, &shells);
            (faces[1].0, faces[3].1)
        };
        // 20 x 20 less the post, 336, and 2 mm further in all round it:
        // less 4 x 4. Never into the block beside it.
        assert_eq!(found(GrowthDirection::Both, 0.0), (384.0, 384.0));
        assert_eq!(found(GrowthDirection::Inward, 0.0), (384.0, 384.0));
        assert_eq!(found(GrowthDirection::Outward, 0.0), (336.0, 336.0));
        // A margin of 9.5 mm to the walls leaves nothing to grow over.
        assert_eq!(found(GrowthDirection::Both, 9.5), (336.0, 336.0));

        // A slope's overhang 0.7 mm wide is not grown; a ledge 3 mm wide is,
        // outward from its edge, but for what the walls take.
        for (ledge, area) in [(0.7, 14.0), (3.0, 60.0 + 2.0 * 18.0)] {
            let layers = vec![
                block(ledge, 0.0, 30.0, 20.0),
                block(0.0, 0.0, 30.0, 20.0),
                block(0.0, 0.0, 30.0, 20.0),
            ];
            let shells = Shells {
                bottom_growth: growth(GrowthDirection::Outward, 0.0),
                ..shells(1, 1)
            };
            assert_eq!(share_faces(&layers, &layers, &shells)[1].1, area);
        }
    }

    #[test]
    fn an_underside_on_support_is_grown_as_one_and_a_bridge_as_a_bridge() {
        use crate::{Growth, GrowthDirection};
        // A 40 mm deck on a post in its middle, 20 to 30 mm; supports hold
        // its left side alone.
        let deck = block(0.0, 0.0, 50.0, 20.0);
        let layers = [
            block(20.0, 0.0, 30.0, 20.0),
            deck.clone(),
            deck.clone(),
            deck,
        ];
        let landing = [
            Landing::Nowhere,
            Landing::On(block(0.0, 0.0, 20.0, 20.0)),
            Landing::Nowhere,
            Landing::Nowhere,
        ];
        let over = super::OverSupport {
            layers: &landing,
            bridgeable: 0,
            walls: 0,
        };
        let slices: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        for interface in [false, true] {
            let shells = Shells {
                interface,
                bottom_growth: Some(Growth {
                    distance: scaled(2.0),
                    direction: GrowthDirection::Both,
                    margin: 0,
                    walls: [0; 2],
                    least: [scaled(0.4); 2],
                }),
                ..shells(1, 1)
            };
            let found = classify_over(
                &slices,
                &slices,
                &slices,
                &[],
                &flat(slices.len()),
                &shells,
                Some(&over),
                &[],
                None,
                &[],
            )
            .unwrap();
            let of = |kind| -> f64 {
                (found[1].iter())
                    .filter(|surface| surface.kind == kind)
                    .map(|surface| surface.area.area_mm2())
                    .sum::<f64>()
                    .round()
            };
            // Each 20 x 20 and 2 mm on over the post.
            assert_eq!(of(SurfaceKind::OverSupport), 440.0, "{interface}");
            assert_eq!(of(SurfaceKind::Bridge), 440.0, "{interface}");
            assert_eq!(of(SurfaceKind::Bottom), 0.0, "{interface}");
        }
    }

    #[test]
    fn a_strip_on_another_share_is_a_crack_of_its_own_beside_a_bridge() {
        // A deck of one share 10 mm wide between two posts of another, with
        // a strip of 0.42 mm on each, and the posts again above it.
        let mut posts = block(0.0, 0.0, 10.0, 20.0);
        posts.extend(block(20.0, 0.0, 30.0, 20.0));
        let deck = block(9.58, 0.0, 20.42, 20.0);
        let own = vec![Vec::new(), deck, Vec::new()];
        let whole = vec![posts.clone(), block(0.0, 0.0, 30.0, 20.0), posts];
        let shells = Shells {
            interface: true,
            ..shells(3, 3)
        };
        // With nothing of the share above it the whole deck is a top as well
        // as a bottom; the strips are tops alone, and the bridge gives up one
        // and a half walls beside each (PrintObject.cpp): 10 mm less twice
        // 0.675, by 20.
        let faces = share_faces(&own, &whole, &shells)[1];
        assert_eq!(faces, (44.0, 173.0));
    }

    #[test]
    fn a_share_is_a_shell_of_its_own_with_interfaces() {
        // A 10 mm block four layers tall; the share is its lower two
        // layers, another filament's the upper two.
        let whole = vec![block(0.0, 0.0, 10.0, 10.0); 4];
        let mut lower = vec![block(0.0, 0.0, 10.0, 10.0); 2];
        lower.extend([Vec::new(), Vec::new()]);
        let mut upper = vec![Vec::new(), Vec::new()];
        upper.extend(vec![block(0.0, 0.0, 10.0, 10.0); 2]);
        let plain = shells(3, 3);
        let own = Shells {
            interface: true,
            ..shells(3, 3)
        };
        // Without, only the part's own top and bottom are faces.
        assert_eq!(share_faces(&lower, &whole, &plain)[1], (0.0, 0.0));
        assert_eq!(share_faces(&upper, &whole, &plain)[2], (0.0, 0.0));
        // With, the lower share has a top under the other filament, and
        // the upper one a bottom on it, laid as a bottom and not a bridge.
        assert_eq!(share_faces(&lower, &whole, &own)[1], (100.0, 0.0));
        assert_eq!(share_faces(&upper, &whole, &own)[2], (0.0, 100.0));
        let slices: Vec<&[ExPolygon]> = upper.iter().map(Vec::as_slice).collect();
        let outlines: Vec<&[ExPolygon]> = whole.iter().map(Vec::as_slice).collect();
        let found = classify(&slices, &outlines, &slices, &[], &flat(4), &own).unwrap();
        assert!(found[2].iter().any(|s| s.kind == SurfaceKind::Bottom));
        assert!(found[2].iter().all(|s| s.kind != SurfaceKind::Bridge));
    }

    #[test]
    fn what_is_under_a_cap_in_another_filament_is_its_shell() {
        // A 10 mm block eight layers tall whose upper two are another
        // filament's.
        let whole = vec![block(0.0, 0.0, 10.0, 10.0); 8];
        let part = |of: std::ops::Range<usize>| -> Vec<Vec<ExPolygon>> {
            (0..8)
                .map(|layer| match of.contains(&layer) {
                    true => whole[layer].clone(),
                    false => Vec::new(),
                })
                .collect()
        };
        let (lower, cap) = (part(0..6), part(6..8));
        let asked = Shells {
            ensure: Ensure::All(scaled(0.4)),
            ..shells(4, 2)
        };
        fn borrow(layers: &[Vec<ExPolygon>]) -> Vec<&[ExPolygon]> {
            layers.iter().map(Vec::as_slice).collect()
        }
        let (slices, outlines, over) = (borrow(&lower), borrow(&whole), borrow(&cap));
        let cap = shell_faces(&over, &outlines, &asked, None, &[]).unwrap();
        let solid = |beside: &[&[Faces]]| -> Vec<usize> {
            let found = classify_over(
                &slices,
                &outlines,
                &slices,
                &whole,
                &flat(8),
                &asked,
                None,
                beside,
                None,
                &[],
            )
            .unwrap();
            (0..8)
                .filter(|layer| found[*layer].iter().any(|own| own.kind == InternalSolid))
                .collect()
        };
        // Four layers with the top itself: the cap's two and two below it.
        assert_eq!(solid(&[&cap]), [1, 4, 5]);
        // The lower filament has no top of its own.
        assert_eq!(solid(&[]), [1]);
    }

    #[test]
    fn a_narrow_crack_that_is_both_top_and_bottom_is_a_top() {
        // Layer 1 has a 1 mm wide strip with nothing above or below it,
        // beside a 10 mm block that runs through all three layers.
        let base = block(0.0, 0.0, 10.0, 10.0);
        let mut with_strip = base.clone();
        with_strip.extend(block(11.0, 0.0, 12.0, 10.0));
        let layers = vec![base.clone(), with_strip, base];
        let found = share_faces(&layers, &layers, &shells(3, 3));
        // Under three outer walls (1.35 mm) wide: a top, not a bottom.
        assert_eq!(found[1], (10.0, 0.0));
        // On the first layer it stays a bottom.
        let first = vec![block(11.0, 0.0, 12.0, 10.0)];
        assert_eq!(share_faces(&first, &first, &shells(3, 3))[0], (0.0, 10.0));
    }

    /// A slab over a gap of 12 mm with a block on it, from a 3 mm nozzle: what
    /// of the slab is bare below and above is narrower than three walls. A
    /// top where tops are laid, in both programs; without them it bridges the
    /// gap here, and is 10 % fill in the air in the reference (the Ginger G1's
    /// stock process, `top_shell_layers` 0).
    #[test]
    fn a_thin_roof_over_a_gap_is_bridged_where_no_tops_are_laid() {
        let mut legs = block(0.0, 0.0, 4.0, 12.0);
        legs.extend(block(16.0, 0.0, 20.0, 12.0));
        let layers = [
            legs,
            block(0.0, 0.0, 20.0, 12.0),
            block(7.0, 3.0, 13.0, 9.0),
        ];
        let laid = |top_layers: usize| {
            let shells = Shells {
                outer_width: scaled(3.2),
                ..shells(top_layers, 3)
            };
            let [_, roof, _] = &kinds(&layers, &shells)[..] else {
                unreachable!()
            };
            let of = |kind| -> f64 { roof.iter().filter(|s| s.0 == kind).map(|s| s.1).sum() };
            (of(Bridge), of(Top))
        };
        assert_eq!(laid(0), (144.0, 0.0));
        assert_eq!(laid(1).0, 0.0);
        assert!(laid(1).1 > 200.0, "{:?}", laid(1));
    }

    #[test]
    fn a_crack_takes_from_the_bottoms_round_it_alone() {
        // Two strips 1 mm wide, 2 mm apart, one a crack of its own and one
        // the rim of a 20 mm block, and twenty strips further off.
        let crack = block(0.0, 0.0, 1.0, 10.0);
        let rim = block(3.0, 0.0, 4.0, 10.0);
        let wide = block(3.0, 0.0, 23.0, 10.0);
        let far: Vec<ExPolygon> = (0..20)
            .map(|at| 40.0 + 5.0 * f64::from(at))
            .flat_map(|x| block(x, 0.0, x + 1.0, 10.0))
            .collect();
        let bottom = [&far[..10], &crack, &wide, &far[10..]].concat();
        let cracks = [&far[..3], &crack, &rim].concat();
        let left = small_cracks_to_top(&cracks, bottom, scaled(0.45)).unwrap();
        // The crack and the three others are gone; the rim lies within the
        // block, which has room beside it.
        let areas: Vec<f64> = left.iter().map(|piece| piece.area_mm2().round()).collect();
        assert_eq!(areas, [vec![10.0; 7], vec![200.0], vec![10.0; 10]].concat());
        // An outline is tidied by the first crack there is, near or far.
        let mut dented = wide.clone();
        dented[0]
            .contour
            .points
            .insert(1, Point2::from_mm(9.0, 0.0));
        let tidied = |cracks: &[ExPolygon]| {
            let left = small_cracks_to_top(cracks, dented.clone(), scaled(0.45)).unwrap();
            left[0].contour.points.len()
        };
        assert_eq!((tidied(&[]), tidied(&far[..1]), tidied(&far)), (5, 4, 4));
    }

    #[test]
    fn what_carries_the_other_regions_turns_a_bridge() {
        // A bridge 10 x 30 mm with no fill of its own beside it, between
        // two posts of another region: across, from one to the other.
        let layer = [vec![Surface::new(
            Bridge,
            block(10.0, 0.0, 20.0, 30.0).remove(0),
        )]];
        let turned = |carried: &[Vec<ExPolygon>]| {
            anchor(&layer, None, carried, &[anchoring()], &|_| 0.0).unwrap()[0][0]
                .angle
                .unwrap()
        };
        let posts = [block(0.0, 0.0, 10.0, 30.0), block(20.0, 0.0, 30.0, 30.0)].concat();
        assert!(turned(&[posts]).abs() < 1e-9);
        // Held by nothing it runs along its longer edges.
        assert!((turned(&[]) - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }
}
