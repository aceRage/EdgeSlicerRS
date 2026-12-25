//! SVG drawings made into parts ("SVG", Gizmos/GLGizmoSVG.cpp with
//! Jobs/EmbossJob.cpp): raised as a text is, flat or off a surface, from
//! the shapes `edge_svg` makes of the file.
//!
//! The drawing is drawn again for the size the part has in its scene
//! (`get_tesselation_tolerance`), so that one drawn larger stays round. The
//! part's own shape units are the reference's whole nanometres, and its size
//! is in its matrix.

use std::sync::Arc;

use edge_3mf::{EmbossShape, SvgVolume};
use edge_geom::ExPolygon;
use edge_mesh::Transform;
pub use edge_svg::{SimpleKind, SimpleShape, SvgError, Unsupported, Warning};

use super::super::{Bed, Model, refused};
use super::surface::raise_on_surface;
use super::{
    EmbossPart, Embossed, NewEmboss, PartKind, Surface, UNION_DELTA, UNION_MAX_HEAL, UP_LIMIT,
    calc_up, normalized, raise, transform_of, turn,
};
use crate::Failure;

/// The depth a new drawing is raised (GLGizmoSVG.cpp `select_shape`).
pub const DEFAULT_DEPTH: f64 = 10.0;

/// The name of a part whose drawing has no file.
const NAMELESS: &str = "SVG shape";

/// An SVG file read, its shapes not made yet.
#[derive(Debug)]
pub struct Drawing {
    pub data: Arc<Vec<u8>>,
    image: edge_svg::Image,
}

/// A drawing taken apart, one part for each of its shapes ("SVG (Split)").
#[derive(Clone, Debug)]
pub struct SplitDrawing {
    pub split: edge_svg::Split,
    /// Of each part, in their order.
    shapes: Vec<DrawnShape>,
}

impl SplitDrawing {
    /// The parts it makes, each called `name` with its number, kept in the
    /// project under names with `group` in them, a word no other drawing
    /// has (GLGizmoSVG.cpp `create_split_part_shape`). `surface` answers
    /// what the part at an offset is cut from; one that cannot follow it is
    /// flat. `filaments` go by [`edge_svg::Split::colours`].
    pub fn raise<S: std::ops::Deref<Target = Surface>>(
        &self,
        name: &str,
        group: &str,
        depth: f64,
        filaments: &[Option<usize>],
        mut surface: impl FnMut([f64; 2]) -> Result<Option<S>, Failure>,
    ) -> Result<Vec<EmbossPart>, Failure> {
        let mut of = vec![None; self.shapes.len()];
        for (colour, filament) in self.split.colours().iter().zip(filaments) {
            for part in &colour.parts {
                of[*part] = *filament;
            }
        }
        let mut made = Vec::with_capacity(self.shapes.len());
        for (at, (shape, part)) in self.shapes.iter().zip(&self.split.parts).enumerate() {
            let entry = Some(format!("3D/svgsplit_{group}_{}.svg", at + 1));
            let raise = |on: Option<&Surface>| {
                shape.raise(depth, PartKind::Normal, on, None, entry.clone())
            };
            let followed = match surface(part.offset)? {
                Some(on) => raise(Some(&on)).ok(),
                None => None,
            };
            let mut raised = match followed {
                Some(raised) => raised,
                None => raise(None)?,
            };
            raised.name = format!("{name}_{at}");
            made.push(EmbossPart {
                made: raised,
                offset: part.offset,
                filament: of[at],
            });
        }
        Ok(made)
    }
}

/// A drawing made into one flat shape, for a part of a size.
#[derive(Clone, Debug)]
pub struct DrawnShape {
    data: Arc<Vec<u8>>,
    shape: Vec<ExPolygon>,
    healed: bool,
    pub warnings: Vec<Warning>,
}

impl Drawing {
    pub fn read(data: Arc<Vec<u8>>) -> Result<Drawing, SvgError> {
        let image = edge_svg::parse(&data)?;
        Ok(Drawing { data, image })
    }

    /// Its shape for a part scaled by `scale` in its scene (the larger of
    /// its width's and its height's). A drawing with nothing to raise in it
    /// gives an empty one.
    pub fn shape(&self, scale: f64) -> Result<DrawnShape, SvgError> {
        let shapes = edge_svg::shapes(&self.image, edge_svg::tolerance(scale))?;
        let each: Vec<Vec<ExPolygon>> = shapes.iter().map(|one| one.shape.clone()).collect();
        let (shape, healed) = edge_text::union_with_delta(&each, UNION_DELTA, UNION_MAX_HEAL)?;
        Ok(DrawnShape {
            warnings: edge_svg::warnings(&self.image, &shapes, healed, scale),
            data: self.data.clone(),
            shape,
            healed,
        })
    }

    /// Takes it apart (SvgSplit.cpp). One with nothing to raise in it has no
    /// parts.
    pub fn split(&self) -> Result<SplitDrawing, SvgError> {
        let split = edge_svg::split(&self.image)?;
        let shapes = (split.parts.iter())
            .map(|part| Drawing::read(Arc::new(part.data.clone()))?.shape(1.0))
            .collect::<Result<_, _>>()?;
        Ok(SplitDrawing { split, shapes })
    }
}

impl DrawnShape {
    pub fn is_empty(&self) -> bool {
        self.shape.is_empty()
    }

    /// Width and height in mm, before the part's own scale.
    pub fn size(&self) -> [f64; 2] {
        edge_text::extents(&self.shape).map_or([0.0; 2], |(low, high)| {
            [
                (high.x - low.x) as f64 * edge_svg::SCALE,
                (high.y - low.y) as f64 * edge_svg::SCALE,
            ]
        })
    }

    /// Its regions, for a picture of it: the outline and holes in mm.
    pub fn regions(&self) -> &[ExPolygon] {
        &self.shape
    }

    /// The part it makes, raised `depth` mm for `kind`, off `surface` when
    /// given one: from the file at `path`, kept in the project as
    /// `path_in_3mf` when it was read from there.
    pub fn raise(
        &self,
        depth: f64,
        kind: PartKind,
        surface: Option<&Surface>,
        path: Option<String>,
        path_in_3mf: Option<String>,
    ) -> Result<NewEmboss, Failure> {
        if !(depth.is_finite() && depth > 0.0) {
            return Err(refused(
                "the depth of a drawing has to be more than nothing",
            ));
        }
        if self.shape.is_empty() {
            return Err(refused("the drawing has nothing in it to raise"));
        }
        let scale = edge_svg::SCALE;
        let mesh = match surface {
            Some(surface) => raise_on_surface(&self.shape, scale, depth, kind, surface)?,
            None => raise(&self.shape, scale, depth, kind)?,
        };
        let name = path.as_deref().or(path_in_3mf.as_deref()).map(stem);
        Ok(NewEmboss {
            name: name
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| NAMELESS.into()),
            volume: Embossed::Svg(Arc::new(SvgVolume {
                shape: EmbossShape {
                    scale,
                    unhealed: !self.healed,
                    depth,
                    use_surface: surface.is_some(),
                    svg_path: path,
                    svg_path_in_3mf: path_in_3mf,
                    ..EmbossShape::default()
                },
                data: self.data.clone(),
            })),
            mesh,
        })
    }
}

/// A file's name without its folder and its ".svg" (`volume_name`).
pub fn stem(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    match file.rsplit_once('.') {
        Some((stem, end)) if end.eq_ignore_ascii_case("svg") => stem.to_owned(),
        _ => file.to_owned(),
    }
}

impl Model {
    /// How long a mm of an embossed part's own frame is in the scene, along
    /// its width, height and depth, with the frame at `frame` in its object
    /// (`calc_scale`).
    pub fn emboss_scale(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        frame: &Transform,
    ) -> Result<[f64; 3], Failure> {
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let world = frame.then(&scene);
        Ok(std::array::from_fn(|axis| {
            world.rows[axis].iter().map(|v| v * v).sum::<f64>().sqrt()
        }))
    }

    /// How far an embossed part with its frame at `frame` in its object is
    /// turned from the up its face suggests, in radians, as it stands in
    /// the scene (SurfaceDrag.cpp `calc_angle`): an object turned, scaled
    /// or mirrored shows its parts so.
    pub fn emboss_angle(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        frame: &Transform,
    ) -> Result<f64, Failure> {
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        Ok(calc_up(&frame.then(&scene), UP_LIMIT).unwrap_or(0.0))
    }

    /// `frame` turned by `angle` (radians) about its own Z as it stands in
    /// the scene, its size there kept whatever it is scaled by
    /// (`do_local_z_rotate`).
    pub fn emboss_turned(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        frame: &Transform,
        angle: f64,
    ) -> Result<Transform, Failure> {
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let back = scene
            .inverse()
            .ok_or_else(|| refused("the object is squashed flat"))?;
        let mut world = frame.then(&scene);
        let place = std::mem::replace(&mut world.rows[3], [0.0; 3]);
        let mut turned = world.then(&transform_of(turn(angle, normalized(world.rows[2]))));
        turned.rows[3] = place;
        Ok(turned.then(&back))
    }

    /// Makes an embossed part a mesh like any other ("Bake"): its triangles
    /// stay with what is on them, and what it was made of is let go.
    pub fn bake_emboss(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        if Embossed::of(&shape.parts[index]).is_none() {
            return Err(refused("that part is a mesh already"));
        }
        self.settle(bed);
        let mut list = shape.parts.clone();
        list[index].text = None;
        list[index].svg = None;
        list[index].decoration = false;
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }

    /// Says where on this computer a drawing's file is, or lets go of it
    /// ("Forget the file path").
    pub fn set_svg_path(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        path: Option<String>,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let Some(svg) = &shape.parts[index].svg else {
            return Err(refused("that part is not an SVG drawing"));
        };
        self.settle(bed);
        let mut svg = (**svg).clone();
        if path.is_some() {
            // Its entry is named after the new file.
            svg.shape.svg_path_in_3mf = None;
        }
        svg.shape.svg_path = path;
        let mut list = shape.parts.clone();
        list[index].svg = Some(Arc::new(svg));
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }

    /// Stands an embossed part's own frame ([`Model::emboss_frame`]) at
    /// `frame`, its mesh as it is with what is painted on it.
    pub fn move_emboss(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        frame: &Transform,
    ) -> Result<(), Failure> {
        let was = self.emboss_frame(object, part)?;
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let back = was
            .inverse()
            .ok_or_else(|| refused("the part is squashed flat"))?;
        self.settle(bed);
        let mut list = shape.parts.clone();
        let held = &mut list[index];
        held.transform = held.transform.then(&back).then(frame);
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }
}
