//! Writes meshes as a STEP file (ISO 10303-21, AP214, millimetres): what the
//! reference has Open CASCADE do (`src/libslic3r/Format/STEPExport.cpp`), by
//! its rules. A mesh is the solid its triangles enclose, those in one plane
//! one face ([`planar`]); round shapes stay as many flat faces as the mesh
//! has. One whose mesh is still that of a STEP file's solid is written as
//! that file has it ([`passed`]). An object of one part is a product by the object's name, one of
//! several an assembly of its parts, and several objects are an assembly of
//! them all. Everything is written where it stands.
//!
//! The file says no time, no user and no folder, so the same model gives the
//! same bytes.

pub(crate) mod passed;
mod planar;

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::atomic::AtomicBool;

use edge_mesh::{Mesh, Transform};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::exact::Exact;
use crate::math::{P3, sub, unit};
use planar::{Flattened, Piece, along, check, flatten};

/// One printed part of an object.
#[derive(Clone, Debug)]
pub struct Shape<'a> {
    pub name: String,
    pub mesh: &'a Mesh,
    /// Takes the mesh to where the part stands.
    pub place: Transform,
    /// Red, green and blue.
    pub colour: Option<[u8; 3]>,
    /// The solids the mesh was made of, where they are to go; written in the
    /// mesh's stead.
    pub exact: Option<Exact<'a>>,
}

/// One object, in one of its copies.
#[derive(Clone, Debug)]
pub struct Object<'a> {
    pub name: String,
    pub parts: Vec<Shape<'a>>,
}

/// What was written (`StepExportReport`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    pub objects: usize,
    pub parts: usize,
    /// Parts written with the surfaces of their source.
    pub exact: usize,
    /// Parts of which at least a piece is a surface, not a solid.
    pub open_parts: usize,
    pub solids: usize,
    pub faces: usize,
    /// What a person should know of, each with its part's name, in the
    /// reference's words.
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("nothing to export")]
    Empty,
    #[error("stopped")]
    Stopped,
}

/// Writes objects as one STEP file; `name` is the file's own, and without
/// its ending that of the assembly of several objects. Given up with
/// [`WriteError::Stopped`] when `stop` is set; what was written by then is
/// no whole file.
pub fn write(
    out: impl Write,
    name: &str,
    objects: &[Object],
    stop: &AtomicBool,
) -> Result<Written, WriteError> {
    let mut written = Written::default();
    let mut solid: Vec<(&str, Vec<Solid>)> = Vec::new();
    for object in objects {
        let flat = (object.parts.par_iter())
            .map(|part| match part.exact {
                Some(_) => Ok(None),
                None => placed(part, stop),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut parts = Vec::new();
        for (part, flat) in object.parts.iter().zip(flat) {
            let warn = |text: String| format!("{}: {text}", part.name);
            if let Some(exact) = &part.exact {
                written.parts += 1;
                written.exact += 1;
                written.solids += exact.solids.len();
                written.faces += exact.faces;
                parts.push(Solid {
                    name: &part.name,
                    made: Made::Exact(exact),
                    colour: part.colour,
                });
                continue;
            }
            let Some(flat) = flat else {
                // One without a triangle is passed over without a word.
                if !part.mesh.triangles.is_empty() {
                    let why = "not exported (every triangle was degenerate)";
                    written.warnings.push(warn(why.to_owned()));
                }
                continue;
            };
            let open = (flat.pieces.iter()).filter(|p| p.open).count();
            written.parts += 1;
            written.open_parts += usize::from(open > 0);
            written.solids += flat.pieces.len() - open;
            written.faces += (flat.pieces.iter().flat_map(|p| &p.shells))
                .map(Vec::len)
                .sum::<usize>();
            let found = [
                (
                    flat.open_sides,
                    "open edges: exported as a surface (shell), not a solid",
                ),
                (
                    flat.crowded_sides,
                    "non-manifold edges: that part is exported as a surface",
                ),
                (
                    flat.flipped_sides,
                    "edges with inconsistent winding: that part is exported as a surface",
                ),
                (flat.turned, "inside-out parts were flipped"),
            ];
            for (count, what) in found.into_iter().filter(|(count, _)| *count > 0) {
                written.warnings.push(warn(format!("{count} {what}")));
            }
            parts.push(Solid {
                name: &part.name,
                made: Made::Flat(flat),
                colour: part.colour,
            });
        }
        if !parts.is_empty() {
            written.objects += 1;
            solid.push((&object.name, parts));
        }
    }
    if solid.is_empty() {
        return Err(WriteError::Empty);
    }
    let mut file = File {
        out,
        at: 0,
        text: String::new(),
        styles: FxHashMap::default(),
        styled: Vec::new(),
        spaces: FxHashMap::default(),
        flat: None,
    };
    file.whole(name, &solid, stop)?;
    Ok(written)
}

struct Solid<'a> {
    name: &'a str,
    made: Made<'a>,
    colour: Option<[u8; 3]>,
}

enum Made<'a> {
    Flat(Flattened),
    Exact(&'a Exact<'a>),
}

fn placed(part: &Shape, stop: &AtomicBool) -> Result<Option<Flattened>, WriteError> {
    check(stop)?;
    let points: Vec<P3> = (part.mesh.vertices.iter())
        .map(|p| part.place.apply(p.map(f64::from)))
        .collect();
    // Mirrored, the triangles are seen from behind.
    if part.place.is_mirrored() {
        let turned: Vec<[u32; 3]> = (part.mesh.triangles.iter())
            .map(|&[a, b, c]| [a, c, b])
            .collect();
        return flatten(&points, &turned, stop);
    }
    flatten(&points, &part.mesh.triangles, stop)
}

/// A number with a point in it, as STEP wants a real, to `digits` after it.
struct Real(f64, f64);

impl std::fmt::Display for Real {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Real(value, digits) = *self;
        // Adding nothing makes -0 a 0.
        let value = (value * digits).round() / digits + 0.0;
        real(f, if value.is_finite() { value } else { self.0 })
    }
}

/// The shortest that reads back the same; only an exponent lacks a point.
fn real(f: &mut std::fmt::Formatter<'_>, value: f64) -> std::fmt::Result {
    let text = format!("{value:?}");
    match text.split_once('e') {
        Some((m, e)) if !m.contains('.') => write!(f, "{m}.E{e}"),
        Some((m, e)) => write!(f, "{m}E{e}"),
        None => f.write_str(
            text.strip_suffix('0')
                .filter(|t| t.ends_with('.'))
                .unwrap_or(&text),
        ),
    }
}

/// A millionth of the finest a mesh has, and that of a direction.
const PLACE: f64 = 1e9;
const DIRECTION: f64 = 1e12;

struct Triple(P3, f64);

impl std::fmt::Display for Triple {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [x, y, z] = self.0.map(|v| Real(v, self.1));
        write!(f, "({x},{y},{z})")
    }
}

/// A list of numbers of entities, on lines of a fair length.
struct Refs<'a>(&'a [u32]);

impl std::fmt::Display for Refs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (k, id) in self.0.iter().enumerate() {
            match k {
                0 => {}
                _ if k % 8 == 0 => f.write_str(",\n")?,
                _ => f.write_char(',')?,
            }
            write!(f, "#{id}")?;
        }
        Ok(())
    }
}

/// Text as ISO 10303-21 has it: what is not plain ASCII by its number.
pub(crate) fn quoted(text: &str) -> String {
    let mut s = String::new();
    // How the characters at hand are being written: 2 or 4 bytes each.
    let mut by = 0;
    for c in text.chars() {
        let now = match c {
            ' '..='~' => 0,
            _ if (c as u32) < 0x1_0000 => 2,
            _ => 4,
        };
        if now != by {
            if by != 0 {
                s.push_str("\\X0\\");
            }
            if now != 0 {
                let _ = write!(s, "\\X{now}\\");
            }
            by = now;
        }
        let _ = match (now, c) {
            (2, _) => write!(s, "{:04X}", c as u32),
            (4, _) => write!(s, "{:08X}", c as u32),
            (_, '\'') => write!(s, "''"),
            (_, '\\') => write!(s, "\\\\"),
            _ => write!(s, "{c}"),
        };
    }
    if by != 0 {
        s.push_str("\\X0\\");
    }
    s
}

/// A product that is written: its definition, its representation and where
/// that has its origin.
#[derive(Clone, Copy)]
struct Product {
    definition: u32,
    shape: u32,
    origin: u32,
}

/// What all products share.
#[derive(Clone, Copy)]
struct Common {
    product: u32,
    stage: u32,
    space: u32,
}

struct File<W> {
    out: W,
    at: u32,
    /// One entity's text, to be written at once.
    text: String,
    /// The style of each colour.
    styles: FxHashMap<[u8; 3], u32>,
    /// What has a colour, each with its context.
    styled: Vec<(u32, u32)>,
    /// The contexts of sources, by their units and how exact they are.
    spaces: FxHashMap<[u64; 3], u32>,
    flat: Option<u32>,
}

impl<W: Write> File<W> {
    fn add(&mut self, what: std::fmt::Arguments<'_>) -> io::Result<u32> {
        self.at += 1;
        self.text.clear();
        let _ = writeln!(self.text, "#{}={what};", self.at);
        self.out.write_all(self.text.as_bytes())?;
        Ok(self.at)
    }

    fn whole(
        &mut self,
        name: &str,
        objects: &[(&str, Vec<Solid>)],
        stop: &AtomicBool,
    ) -> Result<(), WriteError> {
        write!(
            self.out,
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('EdgeSlicer model'),'2;1');\n\
             FILE_NAME('{}','',(''),(''),'EdgeSlicerRS','EdgeSlicer','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n",
            quoted(name)
        )?;
        // One precision for all that is flat: the coarsest.
        let tolerance = (objects.iter().flat_map(|(_, parts)| parts))
            .filter_map(|part| match &part.made {
                Made::Flat(flat) => Some(flat.tolerance),
                Made::Exact(_) => None,
            })
            .reduce(f64::max)
            .unwrap_or(1e-4);
        let common = self.common(tolerance)?;
        let mut products = Vec::new();
        for (name, parts) in objects {
            let product = if let [part] = &parts[..] {
                self.part(name, part, common, stop)?
            } else {
                let mut made = Vec::new();
                for part in parts {
                    made.push((part.name, self.part(part.name, part, common, stop)?));
                }
                self.assembly(name, &made, common)?
            };
            products.push((*name, product));
        }
        if products.len() > 1 {
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            self.assembly(stem, &products, common)?;
        }
        let mut styled = std::mem::take(&mut self.styled);
        styled.sort_unstable();
        for of_one in styled.chunk_by(|a, b| a.0 == b.0) {
            let items: Vec<u32> = of_one.iter().map(|(_, item)| *item).collect();
            self.add(format_args!(
                "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({}),#{})",
                Refs(&items),
                of_one[0].0
            ))?;
        }
        self.out.write_all(b"ENDSEC;\nEND-ISO-10303-21;\n")?;
        self.out.flush()?;
        Ok(())
    }

    fn common(&mut self, tolerance: f64) -> io::Result<Common> {
        let application = self.add(format_args!(
            "APPLICATION_CONTEXT('core data for automotive mechanical design processes')"
        ))?;
        self.add(format_args!(
            "APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{application})"
        ))?;
        let product = self.add(format_args!(
            "PRODUCT_CONTEXT('',#{application},'mechanical')"
        ))?;
        let stage = self.add(format_args!(
            "PRODUCT_DEFINITION_CONTEXT('part definition',#{application},'design')"
        ))?;
        let mm = self.add(format_args!(
            "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))"
        ))?;
        let radian = self.add(format_args!(
            "(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))"
        ))?;
        let steradian = self.add(format_args!(
            "(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())"
        ))?;
        let space = self.space_of([mm, radian, steradian], Real(tolerance, PLACE))?;
        Ok(Common {
            product,
            stage,
            space,
        })
    }

    /// The context of lengths, angles and solid angles in these units.
    fn space_of(&mut self, units: [u32; 3], close: Real) -> io::Result<u32> {
        let [long, angle, solid] = units;
        let close = self.add(format_args!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({close}),#{long},'distance_accuracy_value','confusion accuracy')"
        ))?;
        self.add(format_args!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{close}))\
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#{long},#{angle},#{solid}))REPRESENTATION_CONTEXT('',''))"
        ))
    }

    /// Where everything is measured from.
    fn origin(&mut self) -> io::Result<u32> {
        let point = self.add(format_args!("CARTESIAN_POINT('',(0.,0.,0.))"))?;
        let z = self.add(format_args!("DIRECTION('',(0.,0.,1.))"))?;
        let x = self.add(format_args!("DIRECTION('',(1.,0.,0.))"))?;
        self.add(format_args!("AXIS2_PLACEMENT_3D('',#{point},#{z},#{x})"))
    }

    /// The product itself: its definition and what stands for its shape.
    fn product(&mut self, name: &str, common: Common) -> io::Result<[u32; 2]> {
        let Common { product, stage, .. } = common;
        let product = self.add(format_args!("PRODUCT('{name}','{name}','',(#{product}))"))?;
        self.add(format_args!(
            "PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#{product}))"
        ))?;
        let version = self.add(format_args!(
            "PRODUCT_DEFINITION_FORMATION('','',#{product})"
        ))?;
        let definition = self.add(format_args!(
            "PRODUCT_DEFINITION('design','',#{version},#{stage})"
        ))?;
        let shape = self.add(format_args!(
            "PRODUCT_DEFINITION_SHAPE('','',#{definition})"
        ))?;
        Ok([definition, shape])
    }

    /// Products as one, each where it is.
    fn assembly(
        &mut self,
        name: &str,
        children: &[(&str, Product)],
        common: Common,
    ) -> io::Result<Product> {
        let space = common.space;
        let [definition, of] = self.product(&quoted(name), common)?;
        let origin = self.origin()?;
        let shape = self.add(format_args!(
            "SHAPE_REPRESENTATION('',(#{origin}),#{space})"
        ))?;
        self.add(format_args!(
            "SHAPE_DEFINITION_REPRESENTATION(#{of},#{shape})"
        ))?;
        for (k, (name, child)) in children.iter().enumerate() {
            let (number, name) = (k + 1, quoted(name));
            let used = self.add(format_args!(
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE('{number}','{name}','',#{definition},#{},$)",
                child.definition
            ))?;
            let used = self.add(format_args!(
                "PRODUCT_DEFINITION_SHAPE('Placement','Placement of an item',#{used})"
            ))?;
            let way = self.add(format_args!(
                "ITEM_DEFINED_TRANSFORMATION('','',#{},#{origin})",
                child.origin
            ))?;
            let way = self.add(format_args!(
                "(REPRESENTATION_RELATIONSHIP('','',#{},#{shape})\
                 REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{way})\
                 SHAPE_REPRESENTATION_RELATIONSHIP())",
                child.shape
            ))?;
            self.add(format_args!(
                "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{way},#{used})"
            ))?;
        }
        Ok(Product {
            definition,
            shape,
            origin,
        })
    }

    fn part(
        &mut self,
        name: &str,
        part: &Solid,
        common: Common,
        stop: &AtomicBool,
    ) -> Result<Product, WriteError> {
        let name = quoted(name);
        let [definition, of] = self.product(&name, common)?;
        let origin = self.origin()?;
        let (mut solids, mut surfaces) = (Vec::new(), Vec::new());
        let mut space = common.space;
        match &part.made {
            Made::Flat(flat) => {
                for piece in &flat.pieces {
                    let item = self.piece(&name, piece, stop)?;
                    if piece.open {
                        surfaces.push(item);
                    } else {
                        solids.push(item);
                    }
                }
            }
            Made::Exact(exact) => (solids, space) = self.passed(exact, stop)?,
        }
        if let Some(colour) = part.colour {
            let style = self.style(colour)?;
            for item in solids.iter().chain(&surfaces) {
                let styled = self.add(format_args!("STYLED_ITEM('color',(#{style}),#{item})"))?;
                self.styled.push((space, styled));
            }
        }
        let kind = match (solids.is_empty(), surfaces.is_empty()) {
            (false, true) => "ADVANCED_BREP_SHAPE_REPRESENTATION",
            (true, false) => "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
            _ => "SHAPE_REPRESENTATION",
        };
        solids.extend(surfaces);
        let shape = self.add(format_args!(
            "{kind}('',(#{origin},\n{}),#{space})",
            Refs(&solids)
        ))?;
        self.add(format_args!(
            "SHAPE_DEFINITION_REPRESENTATION(#{of},#{shape})"
        ))?;
        Ok(Product {
            definition,
            shape,
            origin,
        })
    }

    fn style(&mut self, colour: [u8; 3]) -> io::Result<u32> {
        if let Some(held) = self.styles.get(&colour) {
            return Ok(*held);
        }
        let share = Triple(colour.map(|v| f64::from(v) / 255.0), DIRECTION).to_string();
        let share = share.trim_matches(['(', ')']);
        let s = self.add(format_args!("COLOUR_RGB('',{share})"))?;
        let s = self.add(format_args!("FILL_AREA_STYLE_COLOUR('',#{s})"))?;
        let s = self.add(format_args!("FILL_AREA_STYLE('',(#{s}))"))?;
        let s = self.add(format_args!("SURFACE_STYLE_FILL_AREA(#{s})"))?;
        let s = self.add(format_args!("SURFACE_SIDE_STYLE('',(#{s}))"))?;
        let s = self.add(format_args!("SURFACE_STYLE_USAGE(.BOTH.,#{s})"))?;
        let s = self.add(format_args!("PRESENTATION_STYLE_ASSIGNMENT((#{s}))"))?;
        self.styles.insert(colour, s);
        Ok(s)
    }

    /// A solid, or a surface.
    fn piece(&mut self, name: &str, piece: &Piece, stop: &AtomicBool) -> Result<u32, WriteError> {
        let mut points = Vec::with_capacity(piece.points.len());
        for p in &piece.points {
            let point = self.add(format_args!("CARTESIAN_POINT('',{})", Triple(*p, PLACE)))?;
            points.push([point, self.add(format_args!("VERTEX_POINT('',#{point})"))?]);
        }
        check(stop)?;
        let mut edges = Vec::with_capacity(piece.edges.len());
        for &[a, b] in &piece.edges {
            let [from, to] = [a, b].map(|k| piece.points[k as usize]);
            let way = unit(sub(to, from)).unwrap_or([1.0, 0.0, 0.0]);
            let way = self.add(format_args!("DIRECTION('',{})", Triple(way, DIRECTION)))?;
            let way = self.add(format_args!("VECTOR('',#{way},1.)"))?;
            let ([point, a], [_, b]) = (points[a as usize], points[b as usize]);
            let line = self.add(format_args!("LINE('',#{point},#{way})"))?;
            edges.push(self.add(format_args!("EDGE_CURVE('',#{a},#{b},#{line},.T.)"))?);
        }
        let mut shells = Vec::new();
        for shell in &piece.shells {
            check(stop)?;
            let mut faces = Vec::with_capacity(shell.len());
            for face in shell {
                let mut bounds = Vec::with_capacity(face.borders.len());
                for (k, border) in face.borders.iter().enumerate() {
                    let mut uses = Vec::with_capacity(border.len());
                    for &(edge, with) in border {
                        let (edge, with) = (edges[edge as usize], if with { 'T' } else { 'F' });
                        uses.push(
                            self.add(format_args!("ORIENTED_EDGE('',*,*,#{edge},.{with}.)"))?,
                        );
                    }
                    let ring = self.add(format_args!("EDGE_LOOP('',({}))", Refs(&uses)))?;
                    let kind = if k == 0 {
                        "FACE_OUTER_BOUND"
                    } else {
                        "FACE_BOUND"
                    };
                    bounds.push(self.add(format_args!("{kind}('',#{ring},.T.)"))?);
                }
                let origin = self.add(format_args!(
                    "CARTESIAN_POINT('',{})",
                    Triple(face.origin, PLACE)
                ))?;
                let up = face.normal;
                let side = self.add(format_args!(
                    "DIRECTION('',{})",
                    Triple(along(up)[0], DIRECTION)
                ))?;
                let up = self.add(format_args!("DIRECTION('',{})", Triple(up, DIRECTION)))?;
                let axes = self.add(format_args!(
                    "AXIS2_PLACEMENT_3D('',#{origin},#{up},#{side})"
                ))?;
                let plane = self.add(format_args!("PLANE('',#{axes})"))?;
                faces.push(self.add(format_args!(
                    "ADVANCED_FACE('',({}),#{plane},.T.)",
                    Refs(&bounds)
                ))?);
            }
            let kind = if piece.open { "OPEN" } else { "CLOSED" };
            shells.push(self.add(format_args!("{kind}_SHELL('',({}))", Refs(&faces)))?);
        }
        Ok(if piece.open {
            self.add(format_args!(
                "SHELL_BASED_SURFACE_MODEL('{name}',({}))",
                Refs(&shells)
            ))?
        } else if let [one] = shells[..] {
            self.add(format_args!("MANIFOLD_SOLID_BREP('{name}',#{one})"))?
        } else {
            // A cavity's faces look into it, out of the material, as the
            // outer shell's do.
            let mut voids = Vec::new();
            for shell in &shells[1..] {
                voids.push(self.add(format_args!("ORIENTED_CLOSED_SHELL('',*,#{shell},.T.)"))?);
            }
            self.add(format_args!(
                "BREP_WITH_VOIDS('{name}',#{},({}))",
                shells[0],
                Refs(&voids)
            ))?
        })
    }
}
