//! A picture or a gradient put on a part, printed with the filaments at hand
//! (Plater.cpp `apply_image_fill`, ImageFillDialog.cpp): the part is painted
//! with it piece by piece, and where it is asked for on top surfaces or walls
//! as finely as the nozzle goes, a mixed filament of the project's carries it
//! there (`crate::picture`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use edge_3mf::{Kept, Part, PartKind};
use edge_config::mixed::{Row, Turns};
use edge_mesh::Mesh;

use super::{Model, refused};
use crate::picture::params::{Faces, Gradient, Params, Projection, Rgb};
use crate::picture::png::Pixels;
use crate::picture::{lay, paint};
use crate::{Bed, Failure, PaintKind};

const OF_PART: &str = "image_fill_params";
const TOPS_IN: &str = "solid_infill_filament";
const WALLS_IN: &str = "wall_filament";

/// How a picture lies on a part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projecting {
    #[default]
    Flat,
    Wrapped,
    /// By the model's own texture coordinates, which no model here has.
    Texture,
    Box,
}

/// What "Apply image fill" is set to.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFill {
    /// The picture's file by its SHA-256, or a gradient from the first of the
    /// filaments to the last, over the middle one too where that is `true`.
    pub picture: Option<String>,
    pub gradient: Option<bool>,
    pub projecting: Projecting,
    /// 0 to 2 for x, y and z.
    pub axis: usize,
    /// On the faces that face away as well.
    pub through: bool,
    pub from_negative: bool,
    /// With all six sides: turned over where it would read backwards.
    pub reads_outside: bool,
    pub mirror: [bool; 2],
    /// Only where this filament is painted, 0 for all of the part.
    pub only: usize,
    /// The filaments it may use, from 1.
    pub filaments: Vec<usize>,
    /// How small a piece it may decide, in mm; 0 for the part's own triangles.
    pub detail: f32,
    /// How far it is moved, and how much of the part it covers, as shares.
    pub offset: [f32; 2],
    pub scale: f32,
    /// Degrees.
    pub turned: f32,
    pub keep_aspect: bool,
    pub repeat: bool,
    pub tops: bool,
    pub walls: bool,
    /// Walls of one filament a layer, wider where the picture has more of it,
    /// and by how much at the most, in percent.
    pub stripes: bool,
    pub swing: i32,
}

impl Default for ImageFill {
    fn default() -> Self {
        Self {
            picture: None,
            gradient: None,
            projecting: Projecting::Flat,
            axis: 2,
            through: false,
            from_negative: false,
            reads_outside: false,
            mirror: [false; 2],
            only: 0,
            filaments: Vec::new(),
            detail: 1.0,
            offset: [0.0; 2],
            scale: 1.0,
            turned: 0.0,
            keep_aspect: false,
            repeat: false,
            tops: false,
            walls: false,
            stripes: false,
            swing: 40,
        }
    }
}

/// What a part has now, for the window to begin with.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFillNow {
    pub fill: ImageFill,
    /// The filaments painted on the part.
    pub painted: Vec<usize>,
}

/// What became of a part.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFilled {
    pub facets: usize,
    pub filaments: usize,
}

/// How the window shows a fill before it is applied: a square of the area the
/// picture lies in.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFillPreview {
    /// The filament of each place, the top row first; 0 outside the picture.
    pub places: Vec<usize>,
    pub filaments: usize,
    /// How many pieces the part has at the most, and how often its triangles
    /// are cut in four.
    pub facets: usize,
    pub cuts: u32,
}

/// A picture ready to be put on parts: read, and written again as the one kind
/// of file a project holds.
#[derive(Clone, Debug)]
pub struct Picture {
    name: String,
    file: Arc<Vec<u8>>,
    pixels: Arc<Pixels>,
}

impl Picture {
    /// Reads a PNG file of 8 bits a channel.
    pub fn read(file: &[u8]) -> Result<Self, String> {
        let pixels = Pixels::read(file)?;
        let file = pixels.to_png();
        Ok(Self {
            name: edge_3mf::sha256(&file),
            file: Arc::new(file),
            pixels: Arc::new(pixels),
        })
    }

    /// The SHA-256 of its file, which a project names it by.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn file(&self) -> &[u8] {
        &self.file
    }

    pub fn size(&self) -> [usize; 2] {
        [self.pixels.width, self.pixels.height]
    }

    /// As a project holds it: its file goes on as it is.
    fn held(name: &str, file: &Arc<Vec<u8>>) -> Result<Self, String> {
        Ok(Self {
            name: name.to_owned(),
            file: file.clone(),
            pixels: Arc::new(Pixels::read(file)?),
        })
    }
}

impl ImageFill {
    /// The line a project has of it. `filaments` have the colours of a
    /// gradient, `size` is the picture's and `mesh` what it is put on, for the
    /// proportions (ImageFillDialog.cpp `collect`).
    fn params(&self, filaments: &[(usize, Rgb)], size: Option<[usize; 2]>, mesh: &Mesh) -> Params {
        let round = self.projecting == Projecting::Wrapped;
        let gradient = self.gradient.map(|three| {
            let colour = |at: usize| filaments.get(at).map_or([1.0; 3], |(_, colour)| *colour);
            let (first, last) = (colour(0), colour(filaments.len().saturating_sub(1)));
            let three = three && filaments.len() >= 3;
            Gradient {
                three,
                direction: 1,
                stops: if three {
                    [first, colour(filaments.len() / 2), last]
                } else {
                    [first, last, last]
                },
            }
        });
        let axis = self.axis.min(2);
        let mut scale = [self.scale; 2];
        let keeps = self.keep_aspect && size.is_some() && gradient.is_none();
        let keeps = keeps && matches!(self.projecting, Projecting::Flat | Projecting::Wrapped);
        if keeps
            && let Some([width, height]) = size
            && let Some((low, high)) = mesh.bounds()
        {
            let long = |axis: usize| f64::from(high[axis] - low[axis]);
            let (u, v) = lay::across(axis);
            let (along, up) = if round {
                (
                    std::f64::consts::FRAC_PI_2 * (long(u) + long(v)),
                    long(axis),
                )
            } else {
                (long(u), long(v))
            };
            if along > 1e-6 && up > 1e-6 {
                let (own, area) = (width as f64 / height as f64, along / up);
                let short = |by: f64| (f64::from(self.scale) * by) as f32;
                scale = if own >= area {
                    [self.scale, short(area / own)]
                } else {
                    [short(own / area), self.scale]
                };
            }
        }
        let by_axis = matches!(self.projecting, Projecting::Flat | Projecting::Wrapped);
        Params {
            asset: match gradient {
                Some(_) => String::new(),
                None => self.picture.clone().unwrap_or_default(),
            },
            gradient,
            projection: match self.projecting {
                Projecting::Flat => Projection::Planar,
                Projecting::Wrapped => Projection::Cylindrical,
                Projecting::Texture => Projection::MeshUv,
                Projecting::Box => Projection::Box,
            },
            axis,
            from_below: self.from_negative,
            faces: if by_axis && self.through {
                Faces::Through
            } else {
                Faces::Facing
            },
            flip_u: self.mirror[0],
            flip_v: self.mirror[1],
            box_mirror: self.reads_outside,
            offset: self.offset,
            scale,
            turned: self.turned,
            tile: self.repeat,
            tops: self.tops,
            walls: self.walls,
            stripes: self.stripes,
            stripe_depth: self.swing.clamp(5, 80) as f32 / 100.0,
            cuts: if self.detail > 0.0 {
                paint::MOST_CUTS
            } else {
                0
            },
            detail: self.detail.max(0.0),
            background: 0,
            only: self.only,
            allowed: self.filaments.clone(),
            keep_aspect: keeps,
            ..Params::default()
        }
    }

    fn of(params: &Params) -> Self {
        Self {
            picture: (!params.asset.is_empty()).then(|| params.asset.clone()),
            gradient: params.gradient.as_ref().map(|own| own.three),
            projecting: match params.projection {
                Projection::Planar => Projecting::Flat,
                Projection::Cylindrical => Projecting::Wrapped,
                Projection::MeshUv => Projecting::Texture,
                Projection::Box => Projecting::Box,
            },
            axis: params.axis,
            through: params.faces == Faces::Through,
            from_negative: params.from_below,
            reads_outside: params.box_mirror,
            mirror: [params.flip_u, params.flip_v],
            only: params.only,
            filaments: params.allowed.clone(),
            detail: if params.detail > 0.0 {
                params.detail
            } else {
                1.0
            },
            offset: params.offset,
            scale: params.scale[0].max(params.scale[1]),
            turned: params.turned,
            keep_aspect: params.keep_aspect,
            repeat: params.tile,
            tops: params.tops,
            walls: params.walls,
            stripes: params.stripes,
            swing: (params.stripe_depth * 100.0).round() as i32,
        }
    }

    /// The filaments it may use that the model has, with their colours.
    fn colours(&self, model: &Model) -> Vec<(usize, Rgb)> {
        let all = model.filament_colours();
        (all.iter().enumerate())
            .map(|(at, colour)| (at + 1, rgb(colour)))
            .filter(|(filament, _)| self.filaments.contains(filament))
            .collect()
    }
}

impl Model {
    /// The pictures the project's parts and mixed filaments are laid by, by
    /// the SHA-256 of each file.
    pub fn pictures(&self) -> BTreeMap<String, Arc<Vec<u8>>> {
        (self.kept.as_deref())
            .map(Kept::pictures)
            .unwrap_or_default()
    }

    /// One of them, read.
    pub fn picture(&self, name: &str) -> Option<Result<Picture, String>> {
        let pictures = self.pictures();
        Some(Picture::held(name, pictures.get(name)?))
    }

    /// A part that is printed.
    fn printed_part(&self, object: u64, part: u64) -> Result<&Part, Failure> {
        let at = self.object_at(object)?;
        let own = &self.objects[at].shape.parts[self.part_at(at, part)?];
        if own.kind != PartKind::Normal {
            return Err(refused("only a part that is printed is painted"));
        }
        Ok(own)
    }

    /// The row a part's top surfaces or else its walls are laid by, where that
    /// has a picture: its number.
    fn picture_row(
        &self,
        object: u64,
        part: u64,
    ) -> Result<(Option<usize>, Option<usize>), Failure> {
        let (mixed, count) = (self.mixed(), self.filament_count());
        let own = self.printed_part(object, part)?.settings();
        let row = |key: &str| {
            let (_, value) = own.iter().find(|(own, _)| own == key)?;
            let number = value.trim().parse::<usize>().ok()?;
            let row = mixed.row(number).filter(|_| number > count)?;
            (row.turns == Turns::Picture).then_some(number)
        };
        Ok((row(TOPS_IN), row(WALLS_IN)))
    }

    /// What a part's picture is set to, or what the window begins with where it
    /// has none.
    pub fn image_fill(&self, object: u64, part: u64) -> Result<ImageFillNow, Failure> {
        let held = self.printed_part(object, part)?;
        let own = held.settings();
        let params =
            (own.iter().find(|(key, _)| key == OF_PART)).and_then(|(_, line)| Params::read(line));
        let mut fill = params
            .as_ref()
            .map_or_else(ImageFill::default, ImageFill::of);
        if params.is_none() {
            let object = self.objects[self.object_at(object)?].settings();
            let detail = (object.iter())
                .find(|(key, _)| key == "image_fill_detail")
                .and_then(|(_, value)| value.trim().parse::<f32>().ok())
                .or_else(|| {
                    let own = self.underlying()?;
                    own.text("image_fill_detail")?.trim().parse().ok()
                });
            if let Some(detail) = detail.filter(|detail| *detail > 0.0) {
                fill.detail = detail.min(50.0);
            }
        }
        let count = self.filament_count();
        fill.filaments
            .retain(|filament| (1..=count).contains(filament));
        if fill.filaments.is_empty() {
            fill.filaments = (1..=count).collect();
        }
        // The surfaces are the row's to say, and before there was a word for
        // them, those that name it.
        let (tops, walls) = self.picture_row(object, part)?;
        let of_row = (tops.or(walls))
            .and_then(|number| Params::of_row(&self.mixed().row(number)?.picture))
            .filter(|own| own.tops || own.walls);
        (fill.tops, fill.walls) = match of_row {
            Some(own) => (own.tops, own.walls),
            None => (tops.is_some(), walls.is_some()),
        };
        let painted: BTreeSet<usize> = (held.paint.iter().flat_map(|paint| paint.iter()))
            .map(|facet| usize::from(facet.filament))
            .filter(|filament| *filament > 0)
            .collect();
        Ok(ImageFillNow {
            fill,
            painted: painted.into_iter().collect(),
        })
    }

    /// How a fill looks on a part before it is applied, `side` places each way.
    pub fn image_fill_preview(
        &self,
        (object, part): (u64, u64),
        fill: &ImageFill,
        picture: Option<&Picture>,
        side: usize,
    ) -> Result<ImageFillPreview, Failure> {
        let mesh = &self.printed_part(object, part)?.mesh;
        let filaments = fill.colours(self);
        let params = fill.params(&filaments, picture.map(Picture::size), mesh);
        let mut colours = Vec::new();
        let mut has = Vec::with_capacity(side * side);
        for y in 0..side {
            for x in 0..side {
                let place = |at: usize| (at as f32 + 0.5) / side as f32;
                let colour = params.put((place(x), 1.0 - place(y))).and_then(|(u, v)| {
                    match (picture, &params.gradient) {
                        (_, Some(gradient)) => Some(gradient.at(u, v)),
                        (Some(picture), None) => Some(picture.pixels.at(u, v)),
                        (None, None) => None,
                    }
                });
                has.push(colour.map(|colour| {
                    colours.push(colour);
                    colours.len() - 1
                }));
            }
        }
        let solved = paint::solved(&colours, &filaments);
        let cuts = paint::cuts_for(
            paint::longest_edge(mesh),
            params.detail,
            mesh.triangles.len(),
        );
        Ok(ImageFillPreview {
            places: has
                .into_iter()
                .map(|at| at.map_or(0, |at| solved[at]))
                .collect(),
            filaments: solved.iter().collect::<BTreeSet<_>>().len(),
            facets: mesh.triangles.len() * 4usize.pow(cuts),
            cuts,
        })
    }

    /// Puts a picture or a gradient on a part. `picture` is the one it names.
    /// Not as the reference where one filament is all it may use: there it
    /// makes a mix of that and itself, here the paint is all.
    pub fn set_image_fill(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        fill: &ImageFill,
        picture: Option<&Picture>,
    ) -> Result<ImageFilled, Failure> {
        let held = self.printed_part(object, part)?;
        let mesh = held.mesh.clone();
        let before = held.paint_codes(PaintKind::Color);
        let own = held.settings();
        let was = own.iter().find(|(key, _)| key == OF_PART);
        let was = was.and_then(|(_, line)| Params::read(line));
        let filaments = fill.colours(self);
        let mut params = fill.params(&filaments, picture.map(Picture::size), &mesh);
        // It lies where the last one did: a part cut since keeps its piece.
        if let Some(was) = was {
            (params.area, params.frame) = (was.area, was.frame);
        }
        let pixels = picture.map(|picture| picture.pixels.clone());
        let pixels = pixels.filter(|_| params.gradient.is_none());
        if !params.asset.is_empty() && picture.is_none_or(|own| own.name != params.asset) {
            return Err(refused("The image could not be decoded."));
        }
        let painted =
            paint::painted(&mesh, &before, &params, pixels, &filaments).map_err(refused)?;

        // The mixed filament that carries it: the one the part has, or a new one.
        let line = params.text();
        let (tops, walls) = self.picture_row(object, part)?;
        let mut changes = Vec::new();
        let ids: Vec<usize> = filaments.iter().map(|(filament, _)| *filament).collect();
        if let ([a, b, ..], true) = (&ids[..], fill.tops || fill.walls) {
            let mixed = self.mixed();
            let mut rows = mixed.rows().to_vec();
            let held = tops
                .or(walls)
                .and_then(|number| Some(mixed.row(number)?.id));
            let at = held.and_then(|id| rows.iter().position(|row| row.id == id));
            let at = at.unwrap_or_else(|| {
                rows.push(Row::pair(*a, *b, 50));
                rows.len() - 1
            });
            let row = &mut rows[at];
            row.on = true;
            row.turns = Turns::Picture;
            (row.a, row.b) = (*a, *b);
            row.ids.clone_from(&ids);
            row.weights.clear();
            row.picture = line.bytes().map(|byte| format!("{byte:02x}")).collect();
            self.set_mixed(bed, rows)?;
            let mixed = self.mixed();
            let id = mixed.rows().get(at).map(|row| row.id);
            let number = (mixed.numbered().find(|(_, row)| Some(row.id) == id))
                .map(|(number, _)| number)
                .ok_or_else(|| refused("the mixed filament of the picture has no number"))?;
            changes.push((WALLS_IN.to_owned(), Some(number.to_string())));
            if fill.tops {
                changes.push((TOPS_IN.to_owned(), Some(number.to_string())));
            } else if tops.is_some() {
                changes.push((TOPS_IN.to_owned(), None));
            }
        } else {
            for (key, row) in [(TOPS_IN, tops), (WALLS_IN, walls)] {
                if row.is_some() {
                    changes.push((key.to_owned(), None));
                }
            }
        }

        // The part remembers what it was given, with the box it lay in.
        params.cuts = painted.cuts;
        if params.projection != Projection::MeshUv
            && params.area.is_none()
            && let Some((low, high, _)) = paint::corners(&mesh)
        {
            params.area = Some([low[0], low[1], low[2], high[0], high[1], high[2]]);
        }
        changes.push((OF_PART.to_owned(), Some(params.text())));
        self.set_part_settings(bed, object, part, &changes)?;
        self.set_paint(bed, object, PaintKind::Color, &[(part, painted.codes)])?;
        self.keep_pictures(picture.filter(|_| params.gradient.is_none()));
        Ok(ImageFilled {
            facets: painted.pieces,
            filaments: painted.filaments.len(),
        })
    }

    /// Keeps the pictures something still names, `new` among them.
    fn keep_pictures(&mut self, new: Option<&Picture>) {
        let mut pictures = self.pictures();
        if let Some(new) = new {
            pictures.insert(new.name.clone(), new.file.clone());
        }
        let mut named: BTreeSet<String> = (self.mixed().rows().iter())
            .filter(|row| row.turns == Turns::Picture)
            .filter_map(|row| Some(Params::of_row(&row.picture)?.asset))
            .collect();
        named.extend(self.named_by_parts());
        pictures.retain(|name, _| named.contains(name));
        self.hold_pictures(&pictures);
    }

    /// Brings along the pictures the parts of another model have, for its
    /// objects to be added to this one.
    pub(super) fn bring_pictures(&mut self, other: &Model) {
        let others = other.pictures();
        if others.is_empty() {
            return;
        }
        let mut pictures = self.pictures();
        let had = pictures.len();
        for name in other.named_by_parts() {
            if let Some(file) = others.get(&name) {
                pictures.insert(name, file.clone());
            }
        }
        if pictures.len() > had {
            self.hold_pictures(&pictures);
        }
    }

    /// The pictures the parts are laid by.
    fn named_by_parts(&self) -> BTreeSet<String> {
        (self.objects.iter())
            .flat_map(|object| object.shape.parts.iter())
            .flat_map(Part::settings)
            .filter(|(key, _)| key == OF_PART)
            .filter_map(|(_, line)| Some(Params::read(&line)?.asset))
            .collect()
    }

    fn hold_pictures(&mut self, pictures: &BTreeMap<String, Arc<Vec<u8>>>) {
        if pictures.is_empty() && self.pictures().is_empty() {
            return;
        }
        let kept = self.kept.as_deref().cloned().unwrap_or_default();
        self.kept = Some(Arc::new(kept.with_pictures(pictures)));
    }
}

/// A filament's colour, white where it has none that can be read.
fn rgb(colour: &str) -> Rgb {
    let [r, g, b, _] = crate::flush::rgba(colour);
    [r, g, b].map(|part| f32::from(part) / 255.0)
}
