//! The clicker (OutlineObjects.cpp `make_clicker`): a body in the shape of
//! the silhouette with a socket for one mechanical keyboard switch (Cherry
//! MX compatible), and a cap of the same shape pushed onto the switch's
//! stem. And a small print to find which fit a printer needs
//! (`make_clicker_fit_test`).

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};

use crate::bands::{self, Band};
use crate::boxes::{self, CHAMFER_STEP};
use crate::cutter::steps;
use crate::shapes::{
    centre, circle, contains, extents, grown_round, inset, rectangle, square, united,
};
use crate::{Levels, Made, Object, OutlineError, Part, Said};

// The switch, in mm. Opening and plate are from its datasheet; the depth
// and the stem's cross are measured, which is why their fit can be set.
/// The square opening the switch snaps into (`MX_OPENING`).
pub const OPENING: f64 = 14.0;
/// The lip its clips hold on to (`MX_PLATE`).
pub const PLATE: f64 = 1.5;
/// Room for its housing and clips under the lip (`MX_POCKET`).
pub const POCKET: f64 = 16.0;
/// Housing and pins under the lip (`MX_DEPTH`).
pub const DEPTH: f64 = 7.0;
/// The post under the cap that takes the stem (`MX_POST_DIAMETER`).
const POST_DIAMETER: f64 = 5.6;
/// `MX_POST_HEIGHT`.
pub const POST_HEIGHT: f64 = 4.0;
/// The arms of the stem's cross (`MX_CROSS_LENGTH`, `MX_CROSS_WIDTH`).
const CROSS: [f64; 2] = [4.1, 1.3];
/// What is kept round the pocket (`CLICKER_MIN_WALL`).
const MIN_WALL: f64 = 1.2;
/// The tab for a key ring: its hole, the ring round it and its height
/// (`KEYRING_HOLE`, `KEYRING_WIDTH`, `KEYRING_HEIGHT`).
const KEYRING: [f64; 3] = [5.0, 2.5, 3.0];

/// The fits of the three sockets and stubs of the test print, told by one,
/// two and three notches (`CLICKER_FIT_TEST_SOCKET`,
/// `CLICKER_FIT_TEST_STEM`).
pub const TEST_SOCKET_FITS: [f64; 3] = [0.0, 0.1, 0.2];
pub const TEST_STEM_FITS: [f64; 3] = [0.0, 0.05, 0.1];

/// `ClickerParams`, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub body_height: f64,
    pub floor: f64,
    pub chamfer: f64,
    /// Added on every side of the switch's opening: more is looser.
    pub socket_fit: f64,
    /// Added on every side of the cross in the cap: more is looser.
    pub stem_fit: f64,
    /// The switch sits in the middle of the largest circle that fits the
    /// shape, moved by this.
    pub switch_offset: [f64; 2],
    pub cap_thickness: f64,
    /// How far the cap stands out over the body on every side.
    pub cap_overhang: f64,
    pub decoration: bool,
    pub decoration_depth: f64,
    pub decoration_margin: f64,
    pub keyring: bool,
    /// Where the tab is, seen from the middle, in degrees: 0 right, 90 up.
    pub keyring_angle: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            body_height: 11.0,
            floor: 1.2,
            chamfer: 0.6,
            socket_fit: 0.1,
            stem_fit: 0.05,
            switch_offset: [0.0; 2],
            cap_thickness: 2.0,
            cap_overhang: 1.5,
            decoration: true,
            decoration_depth: 0.6,
            decoration_margin: 0.8,
            keyring: false,
            keyring_angle: 90.0,
        }
    }
}

impl Params {
    /// What can be printed, nearest to what is asked for (`sanitize`).
    pub fn printable(&self) -> Self {
        let mut p = self.clone();
        p.floor = p.floor.clamp(0.6, 5.0);
        p.body_height = p.body_height.clamp(p.floor + DEPTH + PLATE, 60.0);
        p.chamfer = p.chamfer.clamp(0.0, p.floor);
        p.socket_fit = p.socket_fit.clamp(-0.2, 0.5);
        p.stem_fit = p.stem_fit.clamp(-0.1, 0.3);
        p.switch_offset = p.switch_offset.map(|by| by.clamp(-200.0, 200.0));
        p.cap_overhang = p.cap_overhang.clamp(0.0, 10.0);
        p.decoration_depth = p.decoration_depth.clamp(0.2, 2.0);
        p.cap_thickness = p
            .cap_thickness
            .clamp((p.decoration_depth + 0.4).max(0.8), 10.0);
        p.decoration_margin = p.decoration_margin.clamp(0.0, 10.0);
        p
    }
}

/// The clicker from above, in the silhouette's frame (`ClickerSections`).
#[derive(Clone, Debug, Default)]
pub struct Sections {
    /// The body's footprint, the key ring's tab included.
    pub body: Vec<ExPolygon>,
    /// Room for the switch in the body, and its opening in the top.
    pub pocket: Vec<ExPolygon>,
    pub opening: Vec<ExPolygon>,
    pub cap: Vec<ExPolygon>,
    /// The post under the cap, the stem's cross cut out of it.
    pub post: Vec<ExPolygon>,
    pub decoration: Vec<Vec<ExPolygon>>,
    pub switch_position: [f64; 2],
    /// The pocket and the least wall round it are within the shape.
    pub fits: bool,
    /// The largest circle in the shape, and the one the switch needs.
    pub inscribed_radius: f64,
    pub needed_radius: f64,
}

/// A cylinder with the stem's cross cut out of it (`stem_post`).
fn stem_post(at: [f64; 2], fit: f64) -> Result<Vec<ExPolygon>, OutlineError> {
    let [long, wide] = CROSS.map(|side| side + 2.0 * fit);
    let cross = united(
        &[rectangle(at, [long, wide])],
        &[rectangle(at, [wide, long])],
    )?;
    let post = circle(at, POST_DIAMETER / 2.0, 48);
    Ok(edge_clip::difference(&[post], &cross)?)
}

/// The key ring's tab, a disc over the shape's edge in the direction asked
/// for, and its hole just outside (`keyring_tab`).
///
/// Not as the reference where the way out from the middle never meets the
/// shape (a crescent, seen towards its opening): it puts the tab in the
/// middle then, on its own in the air of the shape. Here it goes to the
/// shape's furthest point that way.
fn keyring_tab(silhouette: &[ExPolygon], degrees: f64) -> Option<[ExPolygon; 2]> {
    let (low, high) = extents(silhouette)?;
    let middle = centre((low, high));
    let origin = [unscaled(middle.x), unscaled(middle.y)];
    let (sin, cos) = degrees.to_radians().sin_cos();
    let along = |from: [f64; 2], by: f64| [from[0] + cos * by, from[1] + sin * by];
    let reach = unscaled(high.x - low.x).hypot(unscaled(high.y - low.y));
    let inside = (0..=(reach / 0.2) as usize)
        .rev()
        .map(|step| along(origin, step as f64 * 0.2))
        .find(|[x, y]| {
            let point = Point2::from_mm(*x, *y);
            silhouette.iter().any(|region| contains(region, point))
        });
    let edge = inside.or_else(|| {
        let points = silhouette.iter().flat_map(|region| &region.contour.points);
        points
            .map(|p| [unscaled(p.x), unscaled(p.y)])
            .max_by(|a, b| (a[0] * cos + a[1] * sin).total_cmp(&(b[0] * cos + b[1] * sin)))
    })?;
    let [hole, ring, _] = KEYRING;
    let at = along(edge, hole / 2.0 + 0.5);
    Some([
        circle(at, hole / 2.0 + ring, 48),
        circle(at, hole / 2.0, 48),
    ])
}

/// The middle of the largest circle that fits the shape and its radius, in
/// mm, to about half a percent of the shape's size
/// (`largest_inscribed_circle`).
pub fn largest_circle(shape: &[ExPolygon]) -> ([f64; 2], f64) {
    let Some((low, high)) = extents(shape) else {
        return ([0.0; 2], 0.0);
    };
    // How far in a point is, squared; nothing outside the shape.
    let depth = |[x, y]: [f64; 2]| -> Option<f64> {
        let point = Point2 {
            x: x as i64,
            y: y as i64,
        };
        let region = shape.iter().find(|region| contains(region, point))?;
        region
            .rings()
            .map(|ring| to_ring(ring, [x, y]))
            .min_by(f64::total_cmp)
    };
    let middle = centre((low, high));
    let mut best = [middle.x as f64, middle.y as f64];
    let mut deepest = depth(best);
    let mut look = |at: [f64; 2], best: &mut [f64; 2]| {
        if let Some(d) = depth(at)
            && deepest.is_none_or(|before| d > before)
        {
            deepest = Some(d);
            *best = at;
        }
    };
    const GRID: i32 = 48;
    let from = [low.x as f64, low.y as f64];
    let mut step = [
        (high.x - low.x) as f64 / f64::from(GRID),
        (high.y - low.y) as f64 / f64::from(GRID),
    ];
    let mut around = |from: [f64; 2], step: [f64; 2], range: std::ops::RangeInclusive<i32>| {
        for y in range.clone() {
            for x in range.clone() {
                let at = [
                    from[0] + step[0] * f64::from(x),
                    from[1] + step[1] * f64::from(y),
                ];
                look(at, &mut best);
            }
        }
        best
    };
    let mut found = around(from, step, 0..=GRID);
    for _ in 0..4 {
        step = step.map(|by| by / 4.0);
        found = around(found, step, -4..=4);
    }
    deepest.map_or(([0.0; 2], 0.0), |d| {
        let mm = |v: f64| v / edge_geom::UNITS_PER_MM;
        (found.map(mm), mm(d.sqrt()))
    })
}

/// The squared distance to a ring.
fn to_ring(ring: &Polygon, [x, y]: [f64; 2]) -> f64 {
    let points = &ring.points;
    let mut best = f64::MAX;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (ax, ay) = (a.x as f64, a.y as f64);
        let (dx, dy) = (b.x as f64 - ax, b.y as f64 - ay);
        let long = dx * dx + dy * dy;
        let t = if long > 0.0 {
            (((x - ax) * dx + (y - ay) * dy) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (ex, ey) = (ax + dx * t - x, ay + dy * t - y);
        best = best.min(ex * ex + ey * ey);
    }
    best
}

pub fn sections(
    silhouette: &[ExPolygon],
    detail: &Levels,
    params: &Params,
) -> Result<Sections, OutlineError> {
    if silhouette.is_empty() {
        return Ok(Sections::default());
    }
    let p = params.printable();
    let (at, inscribed_radius) = largest_circle(silhouette);
    let at = [at[0] + p.switch_offset[0], at[1] + p.switch_offset[1]];
    let pocket = vec![square(at, POCKET)];
    let with_wall = edge_clip::offset(&pocket, scaled(MIN_WALL), Join::MITER)?;
    let mut body = silhouette.to_vec();
    if p.keyring
        && let Some([tab, hole]) = keyring_tab(silhouette, p.keyring_angle)
    {
        body = edge_clip::difference(&united(silhouette, &[tab])?, &[hole])?;
    }
    Ok(Sections {
        body,
        opening: vec![square(at, OPENING + 2.0 * p.socket_fit)],
        cap: grown_round(silhouette, p.cap_overhang)?,
        post: stem_post(at, p.stem_fit)?,
        decoration: if p.decoration {
            boxes::picture(silhouette, detail, p.decoration_margin)?
        } else {
            Vec::new()
        },
        switch_position: at,
        fits: edge_clip::difference(&with_wall, silhouette)?.is_empty(),
        inscribed_radius,
        // The pocket's corner is the furthest from the middle.
        needed_radius: POCKET / 2.0 * std::f64::consts::SQRT_2 + MIN_WALL,
        pocket,
    })
}

/// A solid body with sockets, each a place and its fit (`socket_body`).
/// The tab is a disc added low down and the hole cut through everything.
fn socket_body(
    footprint: &[ExPolygon],
    tab: Option<&[ExPolygon; 2]>,
    sockets: &[([f64; 2], f64)],
    p: &Params,
) -> Result<(edge_mesh::Mesh, bool), OutlineError> {
    let all = |side: &dyn Fn(f64) -> f64| {
        let squares: Vec<ExPolygon> = (sockets.iter())
            .map(|(at, fit)| square(*at, side(*fit)))
            .collect();
        edge_clip::union_ex(&squares)
    };
    let pockets = all(&|_| POCKET)?;
    let openings = all(&|fit| OPENING + 2.0 * fit)?;
    let lip = p.body_height - PLATE;
    let [_, _, tab_height] = KEYRING;

    // Where the shape changes on the way up.
    let mut heights = vec![0.0, p.floor, lip, p.body_height];
    if p.chamfer > 0.0 {
        let steps = steps(p.chamfer, CHAMFER_STEP);
        heights.extend((1..=steps).map(|i| p.chamfer * i as f64 / steps as f64));
    }
    if tab.is_some() && tab_height < p.body_height {
        heights.push(tab_height);
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-6);

    let with_tab = match tab {
        Some([disc, _]) => united(footprint, std::slice::from_ref(disc))?,
        None => footprint.to_vec(),
    };
    let mut stack = Vec::new();
    for pair in heights.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let z = f64::midpoint(from, to);
        let mut shape = if z < tab_height {
            with_tab.clone()
        } else {
            footprint.to_vec()
        };
        if z < p.chamfer {
            shape = inset(&shape, p.chamfer - z)?;
        }
        if let Some([_, hole]) = tab {
            shape = edge_clip::difference(&shape, std::slice::from_ref(hole))?;
        }
        if z > lip {
            shape = edge_clip::difference(&shape, &openings)?;
        } else if z > p.floor {
            shape = edge_clip::difference(&shape, &pockets)?;
        }
        stack.push(Band { shape, from, to });
    }
    bands::join(&stack)
}

pub fn make(
    silhouette: &[ExPolygon],
    detail: &Levels,
    params: &Params,
) -> Result<Made, OutlineError> {
    if silhouette.is_empty() {
        return Err(OutlineError::said(
            "There is no shape to make a clicker from.",
        ));
    }
    let p = params.printable();
    let sections = sections(silhouette, detail, &p)?;
    if !sections.fits {
        return Err(OutlineError::said(
            "The shape is too small for the switch at this place. Make the clicker larger or move the switch.",
        ));
    }
    let tab = if p.keyring {
        keyring_tab(silhouette, p.keyring_angle)
    } else {
        None
    };
    let (mesh, body_joined) = socket_body(
        silhouette,
        tab.as_ref(),
        &[(sections.switch_position, p.socket_fit)],
        &p,
    )?;
    if mesh.triangles.is_empty() {
        return Err(OutlineError::said(
            "The body of the clicker could not be created.",
        ));
    }
    let body = Object {
        name: "Body".to_owned(),
        parts: vec![Part {
            name: "Body".to_owned(),
            mesh,
            level: None,
        }],
    };
    let cap = boxes::inlaid(
        "Cap",
        &sections.cap,
        &sections.decoration,
        &sections.post,
        p.cap_thickness,
        p.decoration_depth,
        POST_HEIGHT,
    )?;
    let Some((cap, cap_joined)) = cap else {
        return Err(OutlineError::said(
            "The cap of the clicker could not be created.",
        ));
    };
    let joined = body_joined && cap_joined;
    let mut warnings = Vec::new();
    if !joined {
        warnings.push(Said::of(
            "Some parts of the clicker could not be joined into one mesh; they overlap, which still prints correctly.",
        ));
    }
    Ok(Made {
        objects: vec![body, cap],
        joined,
        warnings,
    })
}

/// A tile with three switch sockets and three cap stubs, each with another
/// fit, told by the notches in its front edge.
pub fn fit_test(params: &Params) -> Result<Vec<Object>, OutlineError> {
    let p = params.printable();
    const PITCH: f64 = 22.0;
    let places = [-PITCH, 0.0, PITCH].map(|x| [x, 0.0]);
    let notches = |[x, _]: [f64; 2], front: f64, count: usize| {
        (0..count).map(move |k| {
            let aside = (k as f64 - (count - 1) as f64 / 2.0) * 3.0;
            circle([x + aside, front], 1.0, 24)
        })
    };
    let notched = |plate: &[ExPolygon], front: f64| {
        let marks: Vec<ExPolygon> = (places.iter().enumerate())
            .flat_map(|(i, at)| notches(*at, front, i + 1))
            .collect();
        edge_clip::difference(plate, &edge_clip::union_ex(&marks)?)
    };
    let object = |name: &str, mesh: edge_mesh::Mesh| Object {
        name: name.to_owned(),
        parts: vec![Part {
            name: name.to_owned(),
            mesh,
            level: None,
        }],
    };

    let deep = POCKET + 2.0 * (MIN_WALL + 1.8);
    let tile = notched(&[rectangle([0.0; 2], [3.0 * PITCH, deep])], -deep / 2.0)?;
    let sockets: Vec<([f64; 2], f64)> = places.into_iter().zip(TEST_SOCKET_FITS).collect();
    let (tile, _) = socket_body(&tile, None, &sockets, &p)?;

    const STUB: f64 = 14.0;
    let plates = places.map(|at| square(at, STUB));
    let mut posts = Vec::new();
    for (at, fit) in places.into_iter().zip(TEST_STEM_FITS) {
        posts.extend(stem_post(at, fit)?);
    }
    let (stubs, _) = bands::join(&[
        Band {
            shape: notched(&plates, -STUB / 2.0)?,
            from: 0.0,
            to: 1.2,
        },
        Band {
            shape: posts,
            from: 1.2,
            to: 1.2 + POST_HEIGHT,
        },
    ])?;
    Ok(vec![
        object("Fit test - switch", tile),
        object("Fit test - cap", stubs),
    ])
}
