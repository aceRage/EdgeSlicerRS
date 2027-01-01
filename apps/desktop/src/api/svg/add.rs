//! What the SVG tool makes anew (GLGizmoSVG.cpp `create_volume`,
//! `create_volume_split`, `create_shape`): one part of a file's drawing,
//! one for each of its shapes ("SVG (Split)", SvgSplitDialog.cpp), or a
//! simple shape made without a file ("Shape...", SimpleShapeDialog.cpp).

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use edge_config::mixed::colour_distance;
use edge_engine::emboss::{
    EmbossPart, Surface,
    svg::{DEFAULT_DEPTH, SimpleKind, SimpleShape, SplitDrawing},
};
use serde_json::{Value, json};

use super::*;
use crate::api::{
    matching::{hex, read},
    scene::Stage,
};

/// A filament further than this from a colour is not close to it
/// (`SVG_SPLIT_UNMATCHED_DELTA_E`).
const FAR: f64 = 15.0;

/// What an edit made: the step's name, its part, and its copy when it is an
/// object of its own.
pub(super) type Made = (&'static str, Option<u64>, Option<u64>);

/// A point and the face's normal there, and the frame on it.
pub(in crate::api) type Hit = (([f64; 3], [f64; 3]), Transform);

/// Where what is added goes.
pub(in crate::api) enum Place {
    /// Into an object, where a line of sight met it, or below it.
    In {
        object: u64,
        copy: u64,
        hit: Option<Hit>,
    },
    /// Onto a plate as an object of its own, near a place on it.
    On {
        plate: usize,
        near: Option<(f64, f64)>,
    },
}

impl Place {
    /// What adding several there is called in the history.
    pub(in crate::api) fn step(&self) -> &'static str {
        match self {
            Place::On { .. } => "Add embossed object",
            Place::In { .. } => "Add embossed parts",
        }
    }
}

/// Adds the parts at their place, an object of them called `name`, and
/// answers the first and the copy when it is an object of its own.
pub(in crate::api) fn put(
    stage: &Stage,
    model: &mut Model,
    place: Place,
    kind: PartKind,
    name: String,
    parts: Vec<EmbossPart>,
) -> Result<(Option<u64>, Option<u64>), String> {
    let bed = stage.bed();
    match place {
        Place::On { plate, near } => {
            let copy = model
                .add_emboss_object_of(bed.as_ref(), plate, near, None, name, parts)
                .map_err(fail)?;
            let part = (model.objects().last())
                .and_then(|object| object.shape().part_ids().first().copied());
            Ok((part, Some(copy)))
        }
        Place::In { object, copy, hit } => {
            let hit = hit.map(|(met, _)| met);
            let ids = model
                .add_emboss_parts(bed.as_ref(), object, copy, hit, None, None, kind, parts)
                .map_err(fail)?;
            Ok((ids.first().copied(), None))
        }
    }
}

/// A word for the entries of one drawing in a project
/// (`create_code_group_id`); the same drawing has the same.
fn word_of(data: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    format!("{:08x}", hasher.finish() as u32)
}

/// Whether an entry is one shape of a drawing taken apart
/// (`svg_split_group_of`).
pub(super) fn is_piece(entry: Option<&str>) -> bool {
    entry.is_some_and(|entry| entry.starts_with("3D/svgsplit_"))
}

/// The project's filament nearest a colour, counting from 1, and how far it
/// is from it (`svg_split_nearest_filament`).
pub(in crate::api) fn nearest(colour: [u8; 3], filaments: &[String]) -> Option<(usize, f64)> {
    (filaments.iter().enumerate())
        .filter_map(|(at, held)| Some((at + 1, colour_distance(colour, read(held)?))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// A number the page counts filaments by: 0 is "Default".
fn filament(value: &Value, model: &Model) -> Result<Option<usize>, String> {
    let number = value.as_u64().ok_or("a filament is a number")? as usize;
    if number > model.filament_count() {
        return Err(format!("the project has no filament {number}"));
    }
    Ok((number > 0).then_some(number))
}

/// The simple shape a call describes; what it leaves out is as usual.
fn shape_of(args: &Value) -> Result<SimpleShape, String> {
    let held = args.get("shape").ok_or("the call names no shape")?;
    let usual = SimpleShape::default();
    let kind = needed(held, "kind")?;
    Ok(SimpleShape {
        kind: SimpleKind::of(kind).ok_or_else(|| format!("there is no shape {kind}"))?,
        size: number(held, "size").unwrap_or(usual.size),
        depth: number(held, "depth").unwrap_or(usual.depth),
        points: number(held, "points").map_or(usual.points, |points| points as u32),
        inner: number(held, "inner").unwrap_or(usual.inner),
        corner: number(held, "corner").unwrap_or(usual.corner),
    }
    .within_limits())
}

/// The same for the page.
pub(super) fn told(shape: &SimpleShape) -> Value {
    json!({
        "kind": shape.kind.key(),
        "name": tr(shape.kind.name()),
        "size": shape.size,
        "depth": shape.depth,
        "points": shape.points,
        "inner": shape.inner,
        "corner": shape.corner,
    })
}

/// The file of a simple shape, and where a project keeps it
/// (`simple_shape_path_in_3mf`).
fn made_of(shape: &SimpleShape) -> Result<(Source, String, [f64; 2]), String> {
    let (data, size) = shape
        .file()
        .map_err(|error| refused(&error, shape.kind.name()))?;
    let entry = format!("3D/shape_{}_{}.svg", shape.kind.key(), word_of(&data));
    let source = Source {
        data: Arc::new(data),
        path: None,
    };
    Ok((source, entry, size))
}

impl Session {
    /// `svg_split`: what a drawing comes apart into, for the question which
    /// filament each of its colours has: how many parts, and each colour
    /// with its parts, their area in mm², the filament nearest to it and
    /// whether that is close.
    pub(super) fn svg_split(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let source = source_of(args)?;
        let taken = self.taken_apart(&source)?;
        let filaments = match &stage.file {
            Some(file) => {
                let mut colours = file.model.filament_colours();
                colours.truncate(file.model.filament_count());
                colours
            }
            None => Vec::new(),
        };
        let colours: Vec<Value> = (taken.split.colours().iter())
            .map(|one| {
                let nearest = nearest(one.colour, &filaments);
                json!({
                    "colour": hex(one.colour),
                    "parts": one.parts.len(),
                    "area": one.area,
                    "nearest": nearest.map_or(0, |(number, _)| number),
                    "close": nearest.is_some_and(|(_, distance)| distance <= FAR),
                })
            })
            .collect();
        Ok(json!({
            "name": source.path.as_deref().map(stem),
            "parts": taken.split.parts.len(),
            "covered": taken.split.covered,
            "colours": colours,
            "filaments": filaments,
        }))
    }

    /// A drawing in its parts, in words when there are none.
    fn taken_apart(&self, source: &Source) -> Result<SplitDrawing, String> {
        let name = source.path.as_deref().unwrap_or("svg");
        let refused = |error: SvgError| refused(&error, name);
        let taken = (Drawing::read(source.data.clone()).map_err(refused)?)
            .split()
            .map_err(refused)?;
        if taken.split.parts.is_empty() {
            return Err(fill(
                &tr("SVG file does NOT contain a single path to be embossed (%1%)."),
                &[&name],
            ));
        }
        Ok(taken)
    }

    /// `svg_shape`: a simple shape's outline and size, for the picture
    /// beside its boxes.
    pub(super) fn svg_shape(&self, args: &Value) -> Result<Value, String> {
        let shape = shape_of(args)?;
        let (source, _, size) = made_of(&shape)?;
        let drawing = Drawing::read(source.data)
            .and_then(|drawing| drawing.shape(1.0))
            .map_err(|error| refused(&error, shape.kind.name()))?;
        let (d, view) = path_data(drawing.regions(), 1e-6);
        Ok(json!({ "shape": told(&shape), "size": size, "picture": { "d": d, "box": view } }))
    }

    /// Where a call wants what it adds.
    pub(in crate::api) fn place_of(
        &self,
        stage: &Stage,
        model: &mut Model,
        args: &Value,
    ) -> Result<Place, String> {
        let bed = stage.bed();
        let Some(object) = args.get("object").and_then(Value::as_u64) else {
            if model.plates().is_empty() {
                model.add_plate(bed.as_ref()).map_err(fail)?;
            }
            let plate = stage
                .plate
                .and_then(|id| model.plates().iter().position(|plate| plate.id() == id))
                .unwrap_or(0);
            let near = args
                .get("at")
                .and_then(Value::as_array)
                .and_then(|at| Some((at.first()?.as_f64()?, at.get(1)?.as_f64()?)));
            // `at` is a place in the scene: the plate it lies over, and where
            // on that. Beside them all it is the place nearest on the plate
            // shown.
            let (Some((x, y)), Some(bed)) = (near, bed.as_ref()) else {
                return Ok(Place::On { plate, near });
            };
            let count = model.plates().len();
            let on = |index| {
                let (left, front) = bed.origin(index, count);
                (x - left, y - front)
            };
            let over = (0..count).find(|&index| {
                let (x, y) = on(index);
                (bed.min[0]..=bed.max[0]).contains(&x) && (bed.min[1]..=bed.max[1]).contains(&y)
            });
            let plate = over.unwrap_or(plate);
            return Ok(Place::On {
                plate,
                near: Some(on(plate)),
            });
        };
        let copy = whole(args, "copy")?;
        let met = match (args.get("origin"), args.get("direction")) {
            (Some(_), Some(_)) => model
                .face_hit(
                    bed.as_ref(),
                    copy,
                    three(args, "origin")?,
                    three(args, "direction")?,
                )
                .map_err(fail)?
                .map(|hit| (hit.point, hit.normal)),
            _ => None,
        };
        let hit = match met {
            Some(met) => {
                let frame = model
                    .emboss_frame_on(bed.as_ref(), copy, met, None, None)
                    .map_err(fail)?;
                Some((met, frame))
            }
            None => None,
        };
        Ok(Place::In { object, copy, hit })
    }

    /// What a part at `offset` in the frame of `place` follows, where there
    /// is a surface.
    pub(in crate::api) fn followed(
        &self,
        model: &Model,
        place: &Place,
        offset: [f64; 2],
    ) -> Result<Option<Arc<Surface>>, String> {
        match place {
            Place::In {
                object,
                hit: Some((_, frame)),
                ..
            } => {
                let frame = EmbossPart::place(offset).then(frame);
                self.text_surface(model, *object, None, &frame)
            }
            _ => Ok(None),
        }
    }

    /// Adds a drawing as `kind` (`create_volume`, `CreateVolumesJob`): where
    /// the line of sight meets the copy, following its surface where it can,
    /// else below the object; with no object, an object of its own. With
    /// `split`, a part for each of its shapes, those of its colours in
    /// `filaments`; with `shape`, a simple shape in place of a file, in
    /// `filament`, following the surface when `use_surface`.
    pub(super) fn svg_add(
        &self,
        stage: &Stage,
        model: &mut Model,
        args: &Value,
    ) -> Result<Made, String> {
        let asked = |key: &str| args.get(key).and_then(Value::as_bool);
        let kind = kind_of(text(args, "kind"))?;
        let place = self.place_of(stage, model, args)?;
        let raise = |shape: &DrawnShape, depth, path: Option<String>, entry: Option<String>| {
            let raise =
                |on: Option<&Surface>| shape.raise(depth, kind, on, path.clone(), entry.clone());
            if asked("use_surface") != Some(false)
                && let Some(surface) = self.followed(model, &place, [0.0; 2])?
                && let Ok(made) = raise(Some(&surface))
            {
                return Ok(made);
            }
            raise(None).map_err(fail)
        };
        let together = place.step();
        let (step, name, parts) = if args.get("shape").is_some() {
            let shape = shape_of(args)?;
            let (source, entry, _) = made_of(&shape)?;
            let drawn = self.drawn(&source, 1.0)?;
            let mut made = raise(&drawn, shape.depth, None, Some(entry))?;
            made.name = tr(shape.kind.name());
            let own = match args.get("filament") {
                Some(own) => filament(own, model)?,
                None => None,
            };
            let part = EmbossPart {
                filament: own,
                ..EmbossPart::alone(made)
            };
            (together, part.made.name.clone(), vec![part])
        } else if asked("split") == Some(true) {
            if kind != PartKind::Normal {
                return Err("only printed parts are made of a drawing taken apart".into());
            }
            let source = source_of(args)?;
            let taken = self.taken_apart(&source)?;
            let own = (args.get("filaments").and_then(Value::as_array))
                .map(|list| list.iter().map(|one| filament(one, model)).collect())
                .transpose()?
                .unwrap_or_else(Vec::new);
            let name = (source.path.as_deref().map(stem))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "SVG shape".into());
            let group = word_of(&source.data);
            let parts = taken
                .raise(&name, &group, DEFAULT_DEPTH, &own, |offset| {
                    Ok(self.followed(model, &place, offset)?)
                })
                .map_err(fail)?;
            (together, name, parts)
        } else {
            let source = source_of(args)?;
            let drawn = self.drawn(&source, 1.0)?;
            let made = raise(&drawn, DEFAULT_DEPTH, source.path, None)?;
            ("Add SVG", made.name.clone(), vec![EmbossPart::alone(made)])
        };
        let (part, copy) = put(stage, model, place, kind, name, parts)?;
        Ok((step, part, copy))
    }

    /// Makes a part's simple shape another one (`edit_simple_shape`), in its
    /// place and of its kind, following the surface as it did; it keeps a
    /// name the person gave it.
    pub(super) fn svg_reshape(
        &self,
        stage: &Stage,
        model: &mut Model,
        object: u64,
        part: u64,
        args: &Value,
    ) -> Result<&'static str, String> {
        let bed = stage.bed();
        let copy = whole(args, "copy")?;
        let was = model
            .svg_of(object, part)
            .map_err(fail)?
            .ok_or("that part is not an SVG drawing")?;
        let old = SimpleShape::read(&was.data).ok_or("that part is not a simple shape")?;
        let shape = shape_of(args)?;
        let (source, entry, _) = made_of(&shape)?;
        let frame = model.emboss_frame(object, part).map_err(fail)?;
        let scale = model
            .emboss_scale(bed.as_ref(), copy, &frame)
            .map_err(fail)?;
        let (kind, name) = part_of(model, object, part)?;
        let surface = if was.shape.use_surface {
            Some(
                self.text_surface(model, object, Some(part), &frame)?
                    .ok_or(NO_SURFACE)?,
            )
        } else {
            None
        };
        let mut made = self
            .drawn(&source, scale[0].max(scale[1]))?
            .raise(shape.depth, kind, surface.as_deref(), None, Some(entry))
            .map_err(fail)?;
        let now = tr(shape.kind.name());
        let is_old = |name: &str| name == tr(old.kind.name()) || name == old.kind.name();
        // An object that is the shape alone is called as it is too, which
        // the reference leaves at the old one.
        let alone = (model.objects().iter())
            .any(|held| held.id() == object && held.parts() == 1 && is_old(held.name()));
        if alone {
            model.rename(bed.as_ref(), object, &now).map_err(fail)?;
        }
        made.name = if is_old(&name) { now } else { name };
        model
            .set_emboss(bed.as_ref(), object, part, made, Some(frame), None)
            .map_err(fail)?;
        if let Some(own) = args.get("filament") {
            let own = filament(own, model)?;
            model
                .set_part_filament(bed.as_ref(), object, &[part], own)
                .map_err(fail)?;
        }
        Ok("SVG change")
    }
}

/// A part's kind and name.
pub(super) fn part_of(model: &Model, object: u64, part: u64) -> Result<(PartKind, String), String> {
    (model.objects().iter())
        .find(|held| held.id() == object)
        .and_then(|held| {
            let at = (held.shape().part_ids().iter()).position(|id| *id == part)?;
            let part = &held.shape().parts()[at];
            Some((part.kind, part.name.clone().unwrap_or_default()))
        })
        .ok_or_else(|| "there is no such part".into())
}
