//! Drawings to stand among the letters of a text (InlineShapes.cpp
//! `load_inline_svg`, `BuiltinShapeLibrary`): everything a drawing shows as
//! one shape without its colours, in a box of its own; and the reference's
//! library of them, `resources/shapes/inline`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use edge_geom::{Coord, ExPolygon, Point2, UNITS_PER_MM};
use edge_text::inline::{Anchor, Place, UNIT, Unit};
use serde_json::Value;

use crate::{SvgError, parse, shapes::drawn};

/// `InlineShapeLimits::simplify_above_points`: an outline of more points
/// is made simpler, by steps.
const SIMPLIFY_ABOVE: usize = 5000;
/// `reject_above_points`: one of more is refused.
const MOST_POINTS: usize = 50_000;
/// `max_aspect`: how many times as long as wide.
const MAX_ASPECT: f64 = 64.0;
/// How far a line may stray from its curve, squared, in the unit box's
/// units: a thousandth of its height (`NSVGLineParams(1e6)`).
const TOLERANCE: f64 = 1e6;
/// The largest list and drawing of the library read.
const MAX_FILE: u64 = crate::MAX_BYTES;

/// Which box of a drawing its size and place are taken from
/// (`InlineBoxMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitBox {
    /// The page it is drawn on, whose lower side is the base line.
    Page,
    /// What is drawn.
    Ink,
}

/// Reads a drawing as one shape, its box a million units high (its longer
/// side, for [`UnitBox::Ink`]).
pub fn unit(data: &[u8], of: UnitBox) -> Result<Unit, SvgError> {
    let mut image = parse(data)?;
    if image.shapes.is_empty() {
        return Err(SvgError::Empty);
    }
    let (width, height) = match of {
        UnitBox::Page => (f64::from(image.width), f64::from(image.height)),
        UnitBox::Ink => extent(&image),
    };
    let longest = match of {
        UnitBox::Page => height,
        UnitBox::Ink => width.max(height),
    };
    // Also what is not a number.
    if !(longest > 1e-6 && longest.is_finite() && width.is_finite()) {
        return Err(SvgError::NoSize);
    }
    if of == UnitBox::Page && !(width > 0.0 && width / height <= MAX_ASPECT) {
        return Err(SvgError::TooThin);
    }
    // One mm of the drawing for the box: a million units.
    let scale = (UNIT / UNITS_PER_MM / longest) as f32;
    for shape in &mut image.shapes {
        shape.stroke_width *= scale;
        // A silhouette is solid.
        shape.dashes.clear();
        for point in shape.paths.iter_mut().flat_map(|path| &mut path.points) {
            *point = point.map(|v| v * scale);
        }
    }
    let regions: Vec<ExPolygon> = (drawn(&image, TOLERANCE)?.into_iter())
        .flat_map(|one| one.shape)
        .collect();
    let mut shape = edge_clip::union_ex(&regions)?;
    let count = |shape: &[ExPolygon]| -> usize {
        let rings = shape.iter().flat_map(ExPolygon::rings);
        rings.map(|ring| ring.points.len()).sum()
    };
    if count(&shape) > MOST_POINTS {
        return Err(SvgError::TooComplex);
    }
    let mut tolerance: Coord = 1500;
    while count(&shape) > SIMPLIFY_ABOVE {
        if tolerance > 1500 << 7 {
            return Err(SvgError::TooComplex);
        }
        shape = edge_clip::simplify(&shape, tolerance)?;
        tolerance *= 2;
    }
    let Some((low, high)) = edge_text::extents(&shape) else {
        return Err(SvgError::Empty);
    };
    let (by, size) = match of {
        UnitBox::Page => {
            let size = [width, height].map(|side| (side * UNIT / longest).round() as Coord);
            (Point2 { x: 0, y: size[1] }, size)
        }
        UnitBox::Ink => (
            Point2 {
                x: -low.x,
                y: -low.y,
            },
            [high.x - low.x, high.y - low.y],
        ),
    };
    let aspect = size[0] as f64 / size[1] as f64;
    if !(1.0 / MAX_ASPECT..=MAX_ASPECT).contains(&aspect) && of == UnitBox::Ink {
        return Err(SvgError::TooThin);
    }
    edge_text::translate(&mut shape, by);
    Ok(Unit {
        shape,
        width: size[0],
        height: size[1],
        advance: size[0],
        baseline: 0.0,
    })
}

/// The box round everything a drawing shows, by its points (`bounds`).
fn extent(image: &crate::Image) -> (f64, f64) {
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    let shown = image.shapes.iter().filter(|shape| shape.visible);
    for point in shown.flat_map(|shape| shape.paths.iter().flat_map(|path| &path.points)) {
        for axis in 0..2 {
            low[axis] = low[axis].min(f64::from(point[axis]));
            high[axis] = high[axis].max(f64::from(point[axis]));
        }
    }
    (high[0] - low[0], high[1] - low[1])
}

/// A drawing of the library (`BuiltinShapeInfo`).
#[derive(Clone, Debug)]
pub struct Builtin {
    pub id: String,
    pub name: String,
    pub category: String,
    /// How it stands in a text when it is put there.
    pub place: Place,
    file: String,
    advance: f64,
    baseline: f64,
}

/// The library, its drawings read as they are first asked for; and the
/// person's own that were read, as each change of a text asks for them
/// again.
#[derive(Debug, Default)]
pub struct Library {
    dir: PathBuf,
    shapes: Vec<Builtin>,
    units: Mutex<HashMap<String, Option<Arc<Unit>>>>,
    own: Mutex<Vec<Own>>,
}

/// One of the person's drawings and what it came to.
type Own = (Arc<Vec<u8>>, Option<Arc<Unit>>);

/// How many of the person's own drawings are kept read.
const OWN_KEPT: usize = 64;

impl Library {
    /// The library in the folder `dir`: empty where there is none.
    pub fn open(dir: &Path) -> Library {
        let list = read(&dir.join("manifest.json"))
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok());
        let mut shapes: Vec<Builtin> = Vec::new();
        let entries = list
            .as_ref()
            .and_then(|list| list.get("shapes")?.as_array());
        for entry in entries.into_iter().flatten() {
            if let Some(shape) = builtin(entry)
                && !shapes.iter().any(|held| held.id == shape.id)
            {
                shapes.push(shape);
            }
        }
        Library {
            dir: dir.to_owned(),
            shapes,
            ..Library::default()
        }
    }

    pub fn shapes(&self) -> &[Builtin] {
        &self.shapes
    }

    pub fn find(&self, id: &str) -> Option<&Builtin> {
        self.shapes.iter().find(|shape| shape.id == id)
    }

    /// The drawing called `id`; none when there is none, or its file cannot
    /// be used.
    pub fn unit(&self, id: &str) -> Option<Arc<Unit>> {
        let info = self.find(id)?;
        let mut units = self.units.lock().unwrap_or_else(PoisonError::into_inner);
        units
            .entry(id.to_owned())
            .or_insert_with(|| {
                let data = read(&self.dir.join(&info.file))?;
                let mut unit = unit(&data, UnitBox::Page).ok()?;
                unit.advance = (unit.width as f64 * info.advance).round() as Coord;
                unit.baseline = info.baseline;
                Some(Arc::new(unit))
            })
            .clone()
    }

    /// One of the person's own drawings; none when it cannot be used.
    pub fn own(&self, data: &Arc<Vec<u8>>) -> Option<Arc<Unit>> {
        let held = |own: &[Own]| own.iter().find(|(held, _)| held == data).cloned();
        let lock = || self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, unit)) = held(&lock()) {
            return unit;
        }
        let made = unit(data, UnitBox::Ink).ok().map(Arc::new);
        let mut own = lock();
        if own.len() >= OWN_KEPT {
            own.remove(0);
        }
        own.push((data.clone(), made.clone()));
        made
    }
}

fn read(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_FILE + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= MAX_FILE).then_some(data)
}

/// One entry of the library's list, none when it is not a right one.
fn builtin(entry: &Value) -> Option<Builtin> {
    let word = |key: &str| entry.get(key).and_then(Value::as_str);
    let id = word("id")?;
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-');
    if !(1..=48).contains(&id.len()) || !id.bytes().all(plain) {
        return None;
    }
    let file = word("file").map_or_else(|| format!("{id}.svg"), str::to_owned);
    // In the folder, nowhere else.
    if !(1..=96).contains(&file.len())
        || file == "."
        || file.contains(['/', '\\', ':'])
        || file.contains("..")
    {
        return None;
    }
    let figure = |key: &str, usual: f64, low: f64, high: f64| {
        let value = entry.get(key).and_then(Value::as_f64);
        value.map_or(usual, |value| value.clamp(low, high))
    };
    Some(Builtin {
        id: id.to_owned(),
        name: word("name").unwrap_or(id).to_owned(),
        category: word("category").unwrap_or_default().to_owned(),
        place: Place {
            scale: figure("scale", 1.0, 0.05, 20.0) as f32,
            dy: 0.0,
            gap_l: figure("gap_l", 0.06, -0.5, 2.0) as f32,
            gap_r: figure("gap_r", 0.06, -0.5, 2.0) as f32,
            flip_x: entry.get("flip_x").and_then(Value::as_bool) == Some(true),
            anchor: match word("anchor") {
                Some("x_height_center") => Anchor::XHeightCenter,
                Some("cap_center") => Anchor::CapCenter,
                _ => Anchor::Baseline,
            },
        },
        file,
        advance: figure("advance", 1.0, 0.05, 8.0),
        baseline: figure("baseline", 0.0, -1.0, 1.0),
    })
}
