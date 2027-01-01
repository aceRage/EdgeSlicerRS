//! The solid band behind light walls, which keeps the colours flushed into
//! the sparse fill from showing through them (`flush_light_wall_protection`;
//! LightWallProtection.cpp, Fill.cpp `split_light_wall_bands`).

use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow};
use edge_geom::{Coord, ExPolygon, Point2, scaled};

use crate::{FillError, NarrowFill, Surface, SurfaceKind};

/// How far apart two outlines may be and still be one area, in mm.
const TOUCHES: f64 = 0.05;

/// What the walls of a layer enclose, each region's fill up to the walls'
/// inner edge: regions that share their walls are one area.
pub fn enclosed(inside: &[ExPolygon]) -> Result<Vec<ExPolygon>, ClipError> {
    edge_clip::closing(inside, scaled(TOUCHES), Join::MITER)
}

/// The ground of a region's band: what of its `fill` lies no deeper than
/// `depth` mm in what the walls enclose, and what is too narrow there for a
/// sparse line `width` wide.
pub fn ground(
    fill: &[ExPolygon],
    enclosed: &[ExPolygon],
    depth: f64,
    width: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    let half = width / 2;
    let inner = edge_clip::offset2(enclosed, -scaled(depth) - half, half, Join::MITER)?;
    edge_clip::difference(fill, &inner)
}

/// Takes the band on `ground` out of a layer's sparse fill, whose lines are
/// `width` wide. What is left reaches `overlap` into the band, as it does
/// into the walls; what the band leaves too narrow for a line is the band's
/// where the two touch.
pub fn split(
    surfaces: &mut Vec<Surface>,
    ground: &[ExPolygon],
    width: Coord,
    overlap: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    if ground.is_empty() {
        return Ok(Vec::new());
    }
    let sparse: Vec<ExPolygon> = (surfaces.iter())
        .filter(|surface| surface.kind == SurfaceKind::Sparse)
        .map(|surface| surface.area.clone())
        .collect();
    let shared = edge_clip::intersection(&sparse, ground)?;
    let mut band = edge_clip::opening(&shared, scaled(TOUCHES), Join::MITER)?;
    if band.is_empty() {
        return Ok(band);
    }
    let rest = edge_clip::difference(&sparse, &band)?;
    let mut core = edge_clip::opening(&rest, width / 2, Join::MITER)?;
    let near = edge_clip::offset(&band, scaled(0.01), Join::MITER)?;
    let mut joined = Vec::new();
    for piece in edge_clip::difference(&rest, &core)? {
        let apart = edge_clip::intersection(std::slice::from_ref(&piece), &near)?.is_empty();
        if apart { &mut core } else { &mut joined }.push(piece);
    }
    if !joined.is_empty() {
        joined.append(&mut band);
        // As the reference joins them, with the outlines made to meet.
        let met = edge_clip::offset(&joined, 10, Join::MITER)?;
        band = edge_clip::union_ex(&met)?;
    }
    if !core.is_empty() {
        let wider = edge_clip::offset(&core, overlap.max(0), Join::MITER)?;
        core = edge_clip::intersection(&wider, &sparse)?;
    }
    surfaces.retain(|surface| surface.kind != SurfaceKind::Sparse);
    surfaces.extend((core.into_iter()).map(|area| Surface::new(SurfaceKind::Sparse, area)));
    Ok(band)
}

/// The lines of a band: loops of changing width along its edge, as the walls
/// beside it are laid (`flow`), which stay inside `no_overlap`. Each
/// piece begins nearest the middle `origin_of` gives for a point of it.
pub fn lines(
    band: &[ExPolygon],
    no_overlap: &[ExPolygon],
    flow: &Flow,
    narrow: &NarrowFill,
    origin_of: &dyn Fn(Point2) -> Point2,
) -> Result<Vec<ExtrusionPath>, FillError> {
    let inside = if no_overlap.is_empty() {
        band
    } else {
        no_overlap
    };
    let mut paths = Vec::new();
    for (number, area) in band.iter().enumerate() {
        let Some(&first) = area.contour.points.first() else {
            continue;
        };
        let part = ExtrusionPath::LOOPED | ExtrusionPath::BAND | (number + 1) as u32;
        let own = crate::narrow::loops(area, inside, flow, narrow, part, origin_of(first))?;
        paths.extend(own);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::Polygon;

    fn block(low: [f64; 2], high: [f64; 2]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [
                    (low[0], low[1]),
                    (high[0], low[1]),
                    (high[0], high[1]),
                    (low[0], high[1]),
                ]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn size(areas: &[ExPolygon]) -> f64 {
        areas.iter().map(ExPolygon::area_mm2).sum()
    }

    fn near(is: f64, wanted: f64) {
        assert!((is - wanted).abs() < 0.01, "{is}, not {wanted}");
    }

    #[test]
    fn a_band_goes_round_inside_the_walls_and_the_rest_keeps_its_overlap() {
        let fill = [block([0.0, 0.0], [20.0, 20.0])];
        let inside = enclosed(&[block([0.1, 0.1], [19.9, 19.9])]).unwrap();
        let width = scaled(0.5);
        let ground = ground(&fill, &inside, 1.2, width).unwrap();
        near(size(&ground), 400.0 - 17.4 * 17.4);
        let mut surfaces = vec![
            Surface::new(SurfaceKind::Sparse, fill[0].clone()),
            Surface::new(SurfaceKind::Top, block([30.0, 0.0], [40.0, 10.0])),
        ];
        let band = split(&mut surfaces, &ground, width, scaled(0.1)).unwrap();
        near(size(&band), 400.0 - 17.4 * 17.4);
        let [top, core] = surfaces.as_slice() else {
            panic!("{surfaces:?}");
        };
        assert_eq!(
            (top.kind, core.kind),
            (SurfaceKind::Top, SurfaceKind::Sparse)
        );
        near(core.area.area_mm2(), 17.6 * 17.6);
    }

    /// 3.2 mm of fill with 1.2 mm of band at either side: the 0.8 mm
    /// between is room for a line 0.5 mm wide, and not for one of 1 mm.
    #[test]
    fn what_is_too_narrow_for_a_line_is_the_bands() {
        let fill = block([0.0, 0.0], [20.0, 3.2]);
        let sides = [
            block([0.0, 0.0], [20.0, 1.2]),
            block([0.0, 2.0], [20.0, 3.2]),
        ];
        for (width, left) in [(0.5, 1), (1.0, 0)] {
            let mut surfaces = vec![Surface::new(SurfaceKind::Sparse, fill.clone())];
            let band = split(&mut surfaces, &sides, scaled(width), 0).unwrap();
            assert_eq!(surfaces.len(), left);
            near(size(&band), 64.0 - 16.0 * left as f64);
        }
    }

    #[test]
    fn a_band_is_filled_with_loops_marked_as_its_own() {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap();
        let narrow = NarrowFill {
            nozzle: 0.4,
            seam_gap: edge_config::FloatOrPercent::Percent(10.0),
        };
        let fill = [block([0.0, 0.0], [20.0, 20.0])];
        let mut surfaces = vec![Surface::new(SurfaceKind::Sparse, fill[0].clone())];
        let ground = ground(&fill, &fill, 1.2, scaled(0.45)).unwrap();
        let band = split(&mut surfaces, &ground, scaled(0.45), 0).unwrap();
        let laid = lines(&band, &[], &flow, &narrow, &|_| Point2::default()).unwrap();
        assert!(laid.iter().all(|path| path.looped() && path.is_band()));
        let volume: f64 = laid.iter().map(ExtrusionPath::volume_mm3).sum();
        let whole = size(&band) * 0.2;
        assert!((volume / whole - 1.0).abs() < 0.03, "{volume} of {whole}");
    }
}
