//! What the entities of a file say: curves, surfaces, and the solids their
//! faces and edges make. Lengths come out in millimetres.

use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::StepError;
use crate::curve::Curve;
use crate::math::{Frame, P3, Placement, distance, length, times};
use crate::part21::{Data, Instance, Record, Value};
use crate::spline::{SplineCurve, SplineSurface, default_knots, repeated, weighted};
use crate::surface::{Net, Surface};

/// How deep curves and surfaces may stand on one another.
const DEEPEST: usize = 12;

/// The units of a representation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    /// Millimetres in its unit of length.
    pub length: f64,
    /// Radians in its unit of angle.
    pub angle: f64,
}

impl Units {
    pub const PLAIN: Units = Units {
        length: 1.0,
        angle: 1.0,
    };
}

pub struct Edge {
    pub ends: [usize; 2],
    /// Nothing for a straight one between its ends.
    pub curve: Option<Arc<Curve>>,
    /// The parameters of its ends on the curve.
    pub span: [f64; 2],
}

/// An edge as a loop runs along it.
#[derive(Clone, Copy)]
pub struct Use {
    pub edge: usize,
    pub forward: bool,
}

pub enum Loop {
    Edges(Vec<Use>),
    /// A single point, which can only be a pole.
    Point,
}

pub struct Face {
    pub id: u64,
    pub surface: Arc<Surface>,
    /// Whether the outside is where the surface's normal looks.
    pub outward: bool,
    pub loops: Vec<Loop>,
}

pub struct Shell {
    pub faces: Vec<Face>,
    /// A hollow inside a solid.
    pub hollow: bool,
}

/// Triangles as the file has them.
pub struct Ready {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
}

/// One solid, or the shells of a surface model.
pub struct Shape {
    pub id: u64,
    pub units: Units,
    pub kind: Kind,
    pub points: Vec<P3>,
    pub edges: Vec<Edge>,
    pub shells: Vec<Shell>,
    pub ready: Option<Ready>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Solid,
    Surface,
}

/// The entities of the data by number, with errors that name them.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub data: &'a Data,
}

type Read<T> = Result<T, StepError>;

impl<'a> Reader<'a> {
    pub fn get(&self, id: u64) -> Read<&'a Instance> {
        self.data.instances.get(&id).ok_or_else(|| {
            StepError::Text(format!(
                "#{id} is named but not there; the file is damaged or cut short"
            ))
        })
    }

    fn wrong(&self, id: u64, what: &str) -> StepError {
        let name = (self.data.instances.get(&id)).map_or("nothing", |found| found.name());
        StepError::Entity {
            id,
            name: name.to_owned(),
            what: what.to_owned(),
        }
    }

    /// The values of a plain entity by any of these names.
    fn plain(&self, id: u64, names: &[&str]) -> Read<&'a Record> {
        let found = self.get(id)?;
        found
            .records
            .iter()
            .find(|record| names.contains(&&*record.name))
            .ok_or_else(|| self.wrong(id, &format!("{} is wanted here", names[0])))
    }

    fn value(&self, id: u64, record: &'a Record, at: usize) -> Read<&'a Value> {
        (record.values.get(at)).ok_or_else(|| self.wrong(id, "it has too few values"))
    }

    fn link(&self, id: u64, record: &'a Record, at: usize) -> Read<u64> {
        self.value(id, record, at)?
            .reference()
            .ok_or_else(|| self.wrong(id, &format!("value {} is no reference", at + 1)))
    }

    fn links(&self, id: u64, record: &'a Record, at: usize) -> Read<Vec<u64>> {
        self.value(id, record, at)?
            .list()
            .and_then(|items| items.iter().map(Value::reference).collect())
            .ok_or_else(|| self.wrong(id, &format!("value {} is no list of references", at + 1)))
    }

    fn number(&self, id: u64, record: &'a Record, at: usize) -> Read<f64> {
        self.value(id, record, at)?
            .number()
            .ok_or_else(|| self.wrong(id, &format!("value {} is no number", at + 1)))
    }

    /// `.T.` or `.F.`; one left open counts as true.
    fn truth(&self, id: u64, record: &'a Record, at: usize) -> Read<bool> {
        Ok(self.value(id, record, at)?.word() != Some("F"))
    }

    fn numbers(&self, id: u64, record: &'a Record, at: usize) -> Read<Vec<f64>> {
        self.value(id, record, at)?
            .list()
            .and_then(|items| items.iter().map(Value::number).collect())
            .ok_or_else(|| self.wrong(id, &format!("value {} is no list of numbers", at + 1)))
    }

    /// The coordinates of a point or direction, what is missing being zero.
    fn triple(&self, id: u64, name: &str) -> Read<P3> {
        let record = self.plain(id, &[name])?;
        let found = self.numbers(id, record, 1)?;
        if found.is_empty() || found.len() > 3 {
            return Err(self.wrong(id, "it has not one to three coordinates"));
        }
        let mut triple = [0.0; 3];
        triple[..found.len()].copy_from_slice(&found);
        if triple.iter().any(|c| c.abs() > 1e12) {
            return Err(self.wrong(id, "a coordinate out of all measure"));
        }
        Ok(triple)
    }

    fn point(&self, id: u64, units: Units) -> Read<P3> {
        Ok(times(self.triple(id, "CARTESIAN_POINT")?, units.length))
    }

    /// A vector with its length, in millimetres.
    fn vector(&self, id: u64, units: Units) -> Read<P3> {
        let record = self.plain(id, &["VECTOR"])?;
        let direction = self.triple(self.link(id, record, 1)?, "DIRECTION")?;
        let long = self.number(id, record, 2)? * units.length;
        crate::math::unit(direction)
            .map(|along| times(along, long))
            .filter(|_| long != 0.0)
            .ok_or_else(|| self.wrong(id, "a vector without a direction"))
    }

    /// `AXIS2_PLACEMENT_3D`, and those with fewer values of the same order.
    pub fn frame(&self, id: u64, units: Units) -> Read<Frame> {
        let record = self.plain(
            id,
            &[
                "AXIS2_PLACEMENT_3D",
                "AXIS1_PLACEMENT",
                "AXIS2_PLACEMENT_2D",
            ],
        )?;
        let origin = self.point(self.link(id, record, 1)?, units)?;
        let direction = |at: usize| -> Read<Option<P3>> {
            match record.values.get(at).and_then(Value::reference) {
                Some(link) => self.triple(link, "DIRECTION").map(Some),
                None => Ok(None),
            }
        };
        Ok(match &*record.name {
            "AXIS2_PLACEMENT_2D" => Frame::new(origin, None, direction(2)?),
            "AXIS1_PLACEMENT" => Frame::new(origin, direction(2)?, None),
            _ => Frame::new(origin, direction(2)?, direction(3)?),
        })
    }

    /// Where a placement or a transformation operator puts things.
    pub fn placement(&self, id: u64, units: Units) -> Read<Placement> {
        let found = self.get(id)?;
        let Some(operator) = found.record("CARTESIAN_TRANSFORMATION_OPERATOR") else {
            if let Some(plain) = found.record("CARTESIAN_TRANSFORMATION_OPERATOR_3D") {
                // A name, then axis 1 and 2, the origin, the scale, axis 3.
                let skip = plain.values.len().saturating_sub(5);
                return self.operator(id, &plain.values[skip..], units);
            }
            return Ok(self.frame(id, units)?.placement());
        };
        let mut values = operator.values.to_vec();
        if let Some(third) = found.record("CARTESIAN_TRANSFORMATION_OPERATOR_3D") {
            values.extend(third.values.iter().cloned());
        }
        let skip = values.len().saturating_sub(5);
        self.operator(id, &values[skip..], units)
    }

    fn operator(&self, id: u64, values: &[Value], units: Units) -> Read<Placement> {
        let [first, second, origin, scale, third] = values else {
            return Err(self.wrong(id, "it has too few values"));
        };
        let axis = |value: &Value| -> Read<Option<P3>> {
            (value.reference())
                .map(|link| self.triple(link, "DIRECTION"))
                .transpose()
        };
        let origin = origin
            .reference()
            .ok_or_else(|| self.wrong(id, "it has no origin"))?;
        let mut frame = Frame::new(self.point(origin, units)?, axis(third)?, axis(first)?);
        if let Some(second) = axis(second)?
            && crate::math::dot(frame.y, second) < 0.0
        {
            // The one placement of the format that can mirror.
            frame.y = times(frame.y, -1.0);
        }
        let scale = scale.number().unwrap_or(1.0);
        if !(scale > 0.0 && scale < 1e9) {
            return Err(self.wrong(id, "a scale that is not over zero"));
        }
        let mut placement = frame.placement();
        placement.columns = placement.columns.map(|column| times(column, scale));
        Ok(placement)
    }

    /// The units of a representation, from its context.
    pub fn units(&self, context: u64) -> Read<Units> {
        let mut units = Units::PLAIN;
        let Some(assigned) = self
            .get(context)?
            .record("GLOBAL_UNIT_ASSIGNED_CONTEXT")
            .and_then(|record| record.values.last()?.list())
        else {
            return Ok(units);
        };
        for id in assigned.iter().filter_map(Value::reference) {
            let unit = self.get(id)?;
            if unit.record("LENGTH_UNIT").is_some() {
                units.length = 1000.0 * self.in_si(id, 0)?;
            } else if unit.record("PLANE_ANGLE_UNIT").is_some() {
                units.angle = self.in_si(id, 0)?;
            }
        }
        Ok(units)
    }

    /// How many metres (or radians) a unit is.
    pub fn in_si(&self, id: u64, depth: usize) -> Read<f64> {
        let unit = self.get(id)?;
        if depth > DEEPEST {
            return Err(self.wrong(id, "a unit that is made of itself"));
        }
        if let Some(record) = unit.record("SI_UNIT") {
            // In a plain instance the dimensions come first.
            let prefix = record.values.len().checked_sub(2);
            let prefix = prefix.and_then(|at| record.values[at].word());
            return Ok(match prefix {
                None => 1.0,
                Some("EXA") => 1e18,
                Some("PETA") => 1e15,
                Some("TERA") => 1e12,
                Some("GIGA") => 1e9,
                Some("MEGA") => 1e6,
                Some("KILO") => 1e3,
                Some("HECTO") => 1e2,
                Some("DECA") => 1e1,
                Some("DECI") => 1e-1,
                Some("CENTI") => 1e-2,
                Some("MILLI") => 1e-3,
                Some("MICRO") => 1e-6,
                Some("NANO") => 1e-9,
                Some("PICO") => 1e-12,
                Some("FEMTO") => 1e-15,
                Some("ATTO") => 1e-18,
                Some(_) => return Err(self.wrong(id, "a prefix that is none")),
            });
        }
        let record = unit
            .record("CONVERSION_BASED_UNIT")
            .ok_or_else(|| self.wrong(id, "a unit that is not known"))?;
        let measure = record
            .values
            .last()
            .and_then(Value::reference)
            .ok_or_else(|| self.wrong(id, "a unit without its size"))?;
        let found = self.get(measure)?;
        // `LENGTH_MEASURE_WITH_UNIT(value, unit)`, or its parts apart.
        let (value, of) = found
            .records
            .iter()
            .find_map(|record| match &record.values[..] {
                [value, Value::Ref(of)] => Some((value.number()?, *of)),
                _ => None,
            })
            .ok_or_else(|| self.wrong(measure, "a size without a unit"))?;
        let size = value * self.in_si(of, depth + 1)?;
        if size > 0.0 && size.is_finite() {
            Ok(size)
        } else {
            Err(self.wrong(id, "a unit of no size"))
        }
    }

    /// A curve, with whether the file runs it backwards. A trimmed one gives
    /// the curve it is cut from: where an edge ends, its vertices say.
    fn curve(&self, id: u64, units: Units, depth: usize) -> Read<(Arc<Curve>, bool)> {
        if depth > DEEPEST {
            return Err(self.wrong(id, "a curve that stands on itself"));
        }
        let found = self.get(id)?;
        let spline = |form: &str| -> Read<(Arc<Curve>, bool)> {
            Ok((
                Arc::new(Curve::Spline(self.spline_curve(id, found, form, units)?)),
                false,
            ))
        };
        if found.record("B_SPLINE_CURVE").is_some() && found.records.len() > 1 {
            for form in [
                "B_SPLINE_CURVE_WITH_KNOTS",
                "UNIFORM_CURVE",
                "QUASI_UNIFORM_CURVE",
                "BEZIER_CURVE",
            ] {
                if found.record(form).is_some() {
                    return spline(form);
                }
            }
            return Err(self.wrong(id, "a spline without knots"));
        }
        let record = &found.records[0];
        let positive = |at: usize| -> Read<f64> {
            let size = self.number(id, record, at)? * units.length;
            if size > 0.0 {
                Ok(size)
            } else {
                Err(self.wrong(id, "a size that is not over zero"))
            }
        };
        let frame = || self.frame(self.link(id, record, 1)?, units);
        let curve = match &*record.name {
            "LINE" => Curve::Line {
                origin: self.point(self.link(id, record, 1)?, units)?,
                along: self.vector(self.link(id, record, 2)?, units)?,
            },
            "CIRCLE" => Curve::Circle {
                frame: frame()?,
                radius: positive(2)?,
            },
            "ELLIPSE" => Curve::Ellipse {
                frame: frame()?,
                half: [positive(2)?, positive(3)?],
            },
            "HYPERBOLA" => Curve::Hyperbola {
                frame: frame()?,
                half: [positive(2)?, positive(3)?],
            },
            "PARABOLA" => Curve::Parabola {
                frame: frame()?,
                focal: self.number(id, record, 2)? * units.length,
            },
            "POLYLINE" => {
                let mut points = (self.links(id, record, 1)?.into_iter())
                    .map(|point| self.point(point, units))
                    .collect::<Read<Vec<_>>>()?;
                points.dedup();
                if points.len() < 2 {
                    return Err(self.wrong(id, "a line of fewer than two points"));
                }
                Curve::Polyline(points)
            }
            "B_SPLINE_CURVE_WITH_KNOTS"
            | "UNIFORM_CURVE"
            | "QUASI_UNIFORM_CURVE"
            | "BEZIER_CURVE" => return spline(&record.name),
            "TRIMMED_CURVE" => {
                let (basis, turned) = self.curve(self.link(id, record, 1)?, units, depth + 1)?;
                return Ok((basis, turned != !self.truth(id, record, 4)?));
            }
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => {
                return self.curve(self.link(id, record, 1)?, units, depth + 1);
            }
            "COMPOSITE_CURVE" | "BOUNDARY_CURVE" | "OUTER_BOUNDARY_CURVE" => {
                let mut parts = Vec::new();
                for segment in self.links(id, record, 1)? {
                    let part = self.plain(
                        segment,
                        &[
                            "COMPOSITE_CURVE_SEGMENT",
                            "REPARAMETRISED_COMPOSITE_CURVE_SEGMENT",
                        ],
                    )?;
                    let forward = self.truth(segment, part, 1)?;
                    let piece = self.piece(self.link(segment, part, 2)?, units, depth + 1)?;
                    parts.push(if forward {
                        piece
                    } else {
                        Curve::Part {
                            curve: Arc::new(piece),
                            from: 1.0,
                            to: 0.0,
                        }
                    });
                }
                if parts.is_empty() {
                    return Err(self.wrong(id, "a curve of no segments"));
                }
                Curve::Chain(parts)
            }
            "OFFSET_CURVE_3D" => {
                let (basis, turned) = self.curve(self.link(id, record, 1)?, units, depth + 1)?;
                let by = self.number(id, record, 2)? * units.length;
                Curve::Offset {
                    curve: basis,
                    by: if turned { -by } else { by },
                    reference: self.triple(self.link(id, record, 4)?, "DIRECTION")?,
                }
            }
            "PCURVE" | "DEGENERATE_PCURVE" => {
                let (surface, _) = self.surface(self.link(id, record, 1)?, units, depth + 1)?;
                let holder = self.link(id, record, 2)?;
                let holder =
                    self.plain(holder, &["DEFINITIONAL_REPRESENTATION", "REPRESENTATION"])?;
                let drawn = self.links(id, holder, 1)?;
                let [drawn] = drawn[..] else {
                    return Err(self.wrong(id, "it is not drawn by one curve"));
                };
                // The plane is that of the parameters, not of lengths, so
                // only surfaces whose parameters are lengths both ways or
                // unit-free can be told apart from the rest.
                let scale = match &*surface {
                    Surface::Plane(_) => units,
                    Surface::Spline(_) => Units::PLAIN,
                    _ if units == Units::PLAIN => units,
                    _ => {
                        return Err(self.wrong(
                            id,
                            "an edge given only in the parameters of a surface is read in millimetres and radians only",
                        ));
                    }
                };
                let (curve, turned) = self.curve(drawn, scale, depth + 1)?;
                return Ok((Arc::new(Curve::Upon { surface, curve }), turned));
            }
            _ => return Err(self.wrong(id, "this kind of curve is not read yet")),
        };
        Ok((Arc::new(curve), false))
    }

    /// A curve with ends, run from 0 to 1.
    fn piece(&self, id: u64, units: Units, depth: usize) -> Read<Curve> {
        let found = self.get(id)?;
        let (curve, turned) = self.curve(id, units, depth)?;
        if let Some(record) = found.record("TRIMMED_CURVE") {
            let trim = |at: usize| -> Read<f64> {
                let items = self
                    .value(id, record, at)?
                    .list()
                    .ok_or_else(|| self.wrong(id, "a trim that is no list"))?;
                if let Some(point) = items.iter().find_map(Value::reference) {
                    return Ok(curve.locate(self.point(point, units)?).0);
                }
                let given = (items.iter().find_map(Value::number))
                    .ok_or_else(|| self.wrong(id, "a trim that is neither point nor parameter"))?;
                Ok(match &*curve {
                    Curve::Circle { .. } | Curve::Ellipse { .. } => given * units.angle,
                    _ => given,
                })
            };
            let (from, mut to) = (trim(2)?, trim(3)?);
            if let Some(period) = curve.period() {
                let along = if turned { from - to } else { to - from };
                let mut along = along.rem_euclid(period);
                if along < 1e-9 * period {
                    along = period;
                }
                to = if turned { from - along } else { from + along };
            }
            return Ok(Curve::Part { curve, from, to });
        }
        let Some((from, to)) = curve.domain() else {
            return Err(self.wrong(id, "a curve without ends inside another"));
        };
        let (from, to) = if turned { (to, from) } else { (from, to) };
        Ok(Curve::Part { curve, from, to })
    }

    fn spline_curve(
        &self,
        id: u64,
        found: &'a Instance,
        form: &str,
        units: Units,
    ) -> Read<SplineCurve> {
        // A plain instance starts with its name, then the inherited values;
        // in a complex one every part has its own.
        let (base, shift, knots) = match found.record("B_SPLINE_CURVE") {
            Some(base) => (base, 0, 0),
            None => (&found.records[0], 1, 6),
        };
        let degree = self.number(id, base, shift)? as usize;
        let points = self.links(id, base, shift + 1)?;
        let row = if form == "B_SPLINE_CURVE_WITH_KNOTS" {
            let record = self.plain(id, &[form])?;
            repeated(
                &self.numbers(id, record, knots + 1)?,
                &self.counts(id, record, knots)?,
            )
        } else {
            default_knots(form.trim_end_matches("_CURVE"), degree, points.len())
        };
        let weights = match found.record("RATIONAL_B_SPLINE_CURVE") {
            Some(record) => self.numbers(id, record, 0)?,
            None => vec![1.0; points.len()],
        };
        if weights.len() != points.len() {
            return Err(self.wrong(id, "not as many weights as control points"));
        }
        let points = (points.into_iter().zip(weights))
            .map(|(point, weight)| Ok(weighted(self.point(point, units)?, weight)))
            .collect::<Read<Vec<_>>>()?;
        row.and_then(|row| SplineCurve::new(degree, row, points))
            .map_err(|what| self.wrong(id, &what))
    }

    fn counts(&self, id: u64, record: &'a Record, at: usize) -> Read<Vec<usize>> {
        Ok((self.numbers(id, record, at)?.into_iter())
            .map(|often| often.max(0.0) as usize)
            .collect())
    }

    /// A surface, with whether its normal looks the other way than the
    /// file's.
    fn surface(&self, id: u64, units: Units, depth: usize) -> Read<(Arc<Surface>, bool)> {
        if depth > DEEPEST {
            return Err(self.wrong(id, "a surface that stands on itself"));
        }
        let found = self.get(id)?;
        let spline = |form: &str| -> Read<(Arc<Surface>, bool)> {
            let surface = self.spline_surface(id, found, form, units)?;
            Ok((
                Arc::new(Surface::Spline(Box::new(Net::new(surface)))),
                false,
            ))
        };
        if found.record("B_SPLINE_SURFACE").is_some() && found.records.len() > 1 {
            for form in [
                "B_SPLINE_SURFACE_WITH_KNOTS",
                "UNIFORM_SURFACE",
                "QUASI_UNIFORM_SURFACE",
                "BEZIER_SURFACE",
            ] {
                if found.record(form).is_some() {
                    return spline(form);
                }
            }
            return Err(self.wrong(id, "a spline without knots"));
        }
        let record = &found.records[0];
        let size = |at: usize| Ok::<_, StepError>(self.number(id, record, at)? * units.length);
        let positive = |at: usize| -> Read<f64> {
            size(at).and_then(|size| {
                if size > 0.0 {
                    Ok(size)
                } else {
                    Err(self.wrong(id, "a radius that is not over zero"))
                }
            })
        };
        let frame = || self.frame(self.link(id, record, 1)?, units);
        let surface = match &*record.name {
            "PLANE" => Surface::Plane(frame()?),
            "CYLINDRICAL_SURFACE" => Surface::Cylinder {
                frame: frame()?,
                radius: positive(2)?,
            },
            "CONICAL_SURFACE" => {
                let half = self.number(id, record, 3)? * units.angle;
                let (radius, slope) = (size(2)?, half.tan());
                if radius < 0.0 || half.abs() >= std::f64::consts::FRAC_PI_2 {
                    return Err(self.wrong(id, "a cone that is none"));
                }
                if slope.abs() < 1e-12 {
                    Surface::Cylinder {
                        frame: frame()?,
                        radius: positive(2)?,
                    }
                } else {
                    Surface::Cone {
                        frame: frame()?,
                        radius,
                        slope,
                    }
                }
            }
            "SPHERICAL_SURFACE" => Surface::Sphere {
                frame: frame()?,
                radius: positive(2)?,
            },
            "TOROIDAL_SURFACE" => Surface::Torus {
                frame: frame()?,
                major: positive(2)?,
                minor: positive(3)?,
            },
            "DEGENERATE_TOROIDAL_SURFACE" => {
                let (frame, major, minor) = (frame()?, positive(2)?, positive(3)?);
                if minor <= major {
                    return Err(self.wrong(id, "a degenerate torus that is an ordinary one"));
                }
                spindle(frame, major, minor, self.truth(id, record, 4)?)
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let (curve, turned) = self.curve(self.link(id, record, 1)?, units, depth + 1)?;
                let along = self.vector(self.link(id, record, 2)?, units)?;
                let (surface, back) =
                    Surface::extruded(curve, along).map_err(|what| self.wrong(id, &what))?;
                return Ok((Arc::new(surface), back != turned));
            }
            "SURFACE_OF_REVOLUTION" => {
                let (curve, turned) = self.swept(self.link(id, record, 1)?, units, depth + 1)?;
                let axis = self.frame(self.link(id, record, 2)?, units)?;
                let (surface, back) = Surface::revolved(curve, axis);
                return Ok((Arc::new(surface), back != turned));
            }
            "B_SPLINE_SURFACE_WITH_KNOTS"
            | "UNIFORM_SURFACE"
            | "QUASI_UNIFORM_SURFACE"
            | "BEZIER_SURFACE" => return spline(&record.name),
            "RECTANGULAR_TRIMMED_SURFACE" => {
                let (basis, turned) = self.surface(self.link(id, record, 1)?, units, depth + 1)?;
                let same = self.truth(id, record, 6)? == self.truth(id, record, 7)?;
                return Ok((basis, turned == same));
            }
            "CURVE_BOUNDED_SURFACE" => {
                return self.surface(self.link(id, record, 1)?, units, depth + 1);
            }
            "OFFSET_SURFACE" => {
                let (basis, turned) = self.surface(self.link(id, record, 1)?, units, depth + 1)?;
                let by = size(2)?;
                return Ok((
                    Arc::new(basis.offset(if turned { -by } else { by })),
                    turned,
                ));
            }
            _ => return Err(self.wrong(id, "this kind of surface is not read yet")),
        };
        Ok((Arc::new(surface), false))
    }

    /// The curve a surface is turned from, whose ends count when it has any:
    /// an arc that ends on the axis has a pole there.
    fn swept(&self, id: u64, units: Units, depth: usize) -> Read<(Arc<Curve>, bool)> {
        let trimmed = self.get(id)?.record("TRIMMED_CURVE").is_some();
        let (curve, turned) = self.curve(id, units, depth)?;
        if trimmed && curve.period().is_some() {
            return Ok((Arc::new(self.piece(id, units, depth)?), false));
        }
        Ok((curve, turned))
    }

    fn spline_surface(
        &self,
        id: u64,
        found: &'a Instance,
        form: &str,
        units: Units,
    ) -> Read<SplineSurface> {
        let (base, shift, knots) = match found.record("B_SPLINE_SURFACE") {
            Some(base) => (base, 0, 0),
            None => (&found.records[0], 1, 8),
        };
        let degrees = [
            self.number(id, base, shift)? as usize,
            self.number(id, base, shift + 1)? as usize,
        ];
        let rows = self
            .value(id, base, shift + 2)?
            .list()
            .ok_or_else(|| self.wrong(id, "its control points are no list"))?;
        let counts = [
            rows.len(),
            rows.first().and_then(Value::list).map_or(0, <[_]>::len),
        ];
        let weights: Vec<f64> = match found.record("RATIONAL_B_SPLINE_SURFACE") {
            Some(record) => self
                .value(id, record, 0)?
                .list()
                .and_then(|rows| {
                    (rows.iter())
                        .flat_map(|row| row.list().unwrap_or(&[Value::None]))
                        .map(Value::number)
                        .collect()
                })
                .ok_or_else(|| self.wrong(id, "its weights are no numbers"))?,
            None => vec![1.0; counts[0].saturating_mul(counts[1])],
        };
        let mut points = Vec::with_capacity(weights.len());
        for row in rows {
            let row = (row.list())
                .filter(|row| row.len() == counts[1])
                .ok_or_else(|| {
                    self.wrong(id, "a net of control points with rows of different lengths")
                })?;
            for point in row {
                let link = (point.reference())
                    .ok_or_else(|| self.wrong(id, "a control point that is no reference"))?;
                let weight = (weights.get(points.len()))
                    .ok_or_else(|| self.wrong(id, "not as many weights as control points"))?;
                points.push(weighted(self.point(link, units)?, *weight));
            }
        }
        let rows = if form == "B_SPLINE_SURFACE_WITH_KNOTS" {
            let record = self.plain(id, &[form])?;
            let row = |at: usize| -> Read<Result<Vec<f64>, String>> {
                Ok(repeated(
                    &self.numbers(id, record, knots + 2 + at)?,
                    &self.counts(id, record, knots + at)?,
                ))
            };
            [row(0)?, row(1)?]
        } else {
            let form = form.trim_end_matches("_SURFACE");
            [0, 1].map(|at| default_knots(form, degrees[at], counts[at]))
        };
        let [row_u, row_v] = rows;
        row_u
            .and_then(|row_u| Ok([row_u, row_v?]))
            .and_then(|rows| SplineSurface::new(degrees, rows, counts, points))
            .map_err(|what| self.wrong(id, &what))
    }

    /// A solid or a surface model, by its item of a representation; nothing
    /// for an item that has no surface (a point, an axis, a wire).
    pub fn shape(&self, id: u64, units: Units) -> Read<Option<Shape>> {
        let found = self.get(id)?;
        let Some(record) = found.records.iter().find(|record| is_shape(&record.name)) else {
            if let Some(record) = found.records.iter().find(|record| is_unread(&record.name)) {
                return Err(StepError::Entity {
                    id,
                    name: record.name.to_string(),
                    what: "this kind of solid is not read yet".into(),
                });
            }
            return Ok(None);
        };
        let mut build = Build {
            reader: self,
            units,
            shape: Shape {
                id,
                units,
                kind: Kind::Solid,
                points: vec![],
                edges: vec![],
                shells: vec![],
                ready: None,
            },
            vertices: FxHashMap::default(),
            edges: FxHashMap::default(),
            straight: FxHashMap::default(),
            surfaces: FxHashMap::default(),
        };
        // In a complex instance the name is another part's.
        let first = usize::from(found.records.len() == 1);
        match &*record.name {
            "MANIFOLD_SOLID_BREP" | "FACETED_BREP" | "BREP_WITH_VOIDS" => {
                let outer = (found.record("MANIFOLD_SOLID_BREP")).unwrap_or(record);
                build.shell(self.link(id, outer, first)?, false, 0)?;
                if let Some(voids) = found.record("BREP_WITH_VOIDS") {
                    let last = voids.values.len().saturating_sub(1);
                    for hollow in self.links(id, voids, last)? {
                        build.shell(hollow, true, 0)?;
                    }
                }
            }
            "TESSELLATED_SOLID"
            | "TESSELLATED_SHELL"
            | "TRIANGULATED_SURFACE_SET"
            | "COMPLEX_TRIANGULATED_SURFACE_SET" => {
                if !record.name.ends_with("SOLID") {
                    build.shape.kind = Kind::Surface;
                }
                build.shape.ready = Some(self.tessellated(id, units)?);
            }
            _ => {
                build.shape.kind = Kind::Surface;
                for shell in self.links(id, record, first)? {
                    build.shell(shell, false, 0)?;
                }
            }
        }
        Ok(Some(build.shape))
    }

    /// Triangles the file has ready (AP242 `TESSELLATED_SOLID` and its like).
    fn tessellated(&self, id: u64, units: Units) -> Read<Ready> {
        let mut ready = Ready {
            points: vec![],
            triangles: vec![],
        };
        let found = &self.get(id)?.records[0];
        let faces = if found.name.ends_with("SURFACE_SET") {
            vec![id]
        } else {
            self.links(id, found, 1)?
        };
        let mut lists: FxHashMap<u64, u32> = FxHashMap::default();
        for face in faces {
            let record = &self.get(face)?.records[0];
            // `name, coordinates, pnmax, normals`, for a face its exact one,
            // then `pnindex` and the triangles, or strips and fans.
            let after = match &*record.name {
                "TRIANGULATED_FACE" | "COMPLEX_TRIANGULATED_FACE" => 5,
                "TRIANGULATED_SURFACE_SET" | "COMPLEX_TRIANGULATED_SURFACE_SET" => 4,
                _ => return Err(self.wrong(face, "this kind of tessellation is not read yet")),
            };
            let list = self.link(face, record, 1)?;
            let coordinates = self.plain(list, &["COORDINATES_LIST"])?;
            let rows = (self.value(list, coordinates, 2)?.list())
                .ok_or_else(|| self.wrong(list, "its coordinates are no list"))?;
            let start = match lists.get(&list) {
                Some(&start) => start,
                None => {
                    let start = ready.points.len() as u32;
                    for row in rows {
                        let row: Option<Vec<f64>> = row
                            .list()
                            .and_then(|row| row.iter().map(Value::number).collect());
                        let row: Option<P3> = row.and_then(|row| row.try_into().ok());
                        let row = row.ok_or_else(|| self.wrong(list, "a point that is none"))?;
                        ready.points.push(times(row, units.length));
                    }
                    lists.insert(list, start);
                    start
                }
            };
            let named = self.numbers(face, record, after)?;
            let corner = |number: f64| -> Read<u32> {
                // Without an index of its own a face counts in the list's.
                let point = if named.is_empty() {
                    number
                } else {
                    (number >= 1.0)
                        .then(|| named.get(number as usize - 1).copied())
                        .flatten()
                        .unwrap_or(0.0)
                };
                if point >= 1.0 && point <= rows.len() as f64 {
                    Ok(start + point as u32 - 1)
                } else {
                    Err(self.wrong(face, "a triangle with a corner that is not there"))
                }
            };
            let runs = |at: usize| -> Read<Vec<Vec<u32>>> {
                (self.value(face, record, at)?.list())
                    .ok_or_else(|| self.wrong(face, "its triangles are no list"))?
                    .iter()
                    .map(|run| {
                        (run.list().unwrap_or(&[]).iter())
                            .map(|number| corner(number.number().unwrap_or(0.0)))
                            .collect()
                    })
                    .collect()
            };
            let mut add = |[a, b, c]: [u32; 3]| {
                if a != b && b != c && c != a {
                    ready.triangles.push([a, b, c]);
                }
            };
            if record.name.starts_with("COMPLEX") {
                for strip in runs(after + 1)? {
                    for (k, three) in strip.windows(3).enumerate() {
                        let [a, b, c] = [three[0], three[1], three[2]];
                        add(if k % 2 == 0 { [a, b, c] } else { [b, a, c] });
                    }
                }
                for fan in runs(after + 2)? {
                    for pair in fan.get(1..).unwrap_or(&[]).windows(2) {
                        add([fan[0], pair[0], pair[1]]);
                    }
                }
            } else {
                for three in runs(after + 1)? {
                    let three: [u32; 3] = (three.try_into())
                        .map_err(|_| self.wrong(face, "a triangle without three corners"))?;
                    add(three);
                }
            }
        }
        Ok(ready)
    }
}

/// One sheet of a torus whose tube is wider than its ring, which cuts
/// through itself: the arc of the outer or the inner part of the tube, which
/// ends on the axis, turned about it.
fn spindle(frame: Frame, major: f64, minor: f64, outer: bool) -> Surface {
    let end = (-major / minor).acos();
    let circle = Curve::Circle {
        frame: Frame {
            origin: frame.point(major, 0.0, 0.0),
            x: frame.x,
            y: frame.z,
            z: times(frame.y, -1.0),
        },
        radius: minor,
    };
    let (from, to) = if outer {
        (-end, end)
    } else {
        (end, std::f64::consts::TAU - end)
    };
    Surface::Revolution {
        curve: Arc::new(Curve::Part {
            curve: Arc::new(circle),
            from,
            to,
        }),
        frame,
    }
}

/// Whether an item of a representation is a shape with a surface that is
/// read here.
pub fn is_shape(name: &str) -> bool {
    matches!(
        name,
        "MANIFOLD_SOLID_BREP"
            | "FACETED_BREP"
            | "BREP_WITH_VOIDS"
            | "SHELL_BASED_SURFACE_MODEL"
            | "FACE_BASED_SURFACE_MODEL"
            | "TESSELLATED_SOLID"
            | "TESSELLATED_SHELL"
            | "TRIANGULATED_SURFACE_SET"
            | "COMPLEX_TRIANGULATED_SURFACE_SET"
    )
}

/// Solids the format has that are made some other way.
pub fn is_unread(name: &str) -> bool {
    matches!(
        name,
        "CSG_SOLID"
            | "BOOLEAN_RESULT"
            | "BLOCK"
            | "RIGHT_ANGULAR_WEDGE"
            | "RIGHT_CIRCULAR_CONE"
            | "RIGHT_CIRCULAR_CYLINDER"
            | "SPHERE"
            | "TORUS"
            | "EXTRUDED_AREA_SOLID"
            | "REVOLVED_AREA_SOLID"
            | "EXTRUDED_FACE_SOLID"
            | "REVOLVED_FACE_SOLID"
            | "SWEPT_DISK_SOLID"
            | "SOLID_REPLICA"
            | "HALF_SPACE_SOLID"
    )
}

/// A shape while its shells are read; what two faces share is read once.
struct Build<'r, 'a> {
    reader: &'r Reader<'a>,
    units: Units,
    shape: Shape,
    vertices: FxHashMap<u64, usize>,
    edges: FxHashMap<u64, usize>,
    /// Edges of loops that are only points, by the vertices they join.
    straight: FxHashMap<[usize; 2], usize>,
    surfaces: FxHashMap<u64, (Arc<Surface>, bool)>,
}

impl<'a> Build<'_, 'a> {
    fn shell(&mut self, id: u64, hollow: bool, depth: usize) -> Read<()> {
        let reader = self.reader;
        let found = reader.get(id)?;
        if depth > DEEPEST {
            return Err(reader.wrong(id, "a shell that is made of itself"));
        }
        if let Some(record) = (found.records.iter()).find(|record| {
            matches!(
                &*record.name,
                "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL"
            )
        }) {
            let forward = reader.truth(id, record, 3)?;
            let first = self.shape.shells.len();
            self.shell(reader.link(id, record, 2)?, hollow, depth + 1)?;
            if !forward {
                for shell in &mut self.shape.shells[first..] {
                    for face in &mut shell.faces {
                        face.outward = !face.outward;
                    }
                }
            }
            return Ok(());
        }
        let record = reader.plain(id, &["CLOSED_SHELL", "OPEN_SHELL", "CONNECTED_FACE_SET"])?;
        let mut shell = Shell {
            faces: vec![],
            hollow,
        };
        for face in reader.links(id, record, 1)? {
            shell.faces.push(self.face(face, 0)?);
        }
        self.shape.shells.push(shell);
        Ok(())
    }

    fn face(&mut self, id: u64, depth: usize) -> Read<Face> {
        let reader = self.reader;
        let found = reader.get(id)?;
        if depth > DEEPEST {
            return Err(reader.wrong(id, "a face that is made of itself"));
        }
        if let Some(record) = found.record("ORIENTED_FACE") {
            let mut face = self.face(reader.link(id, record, 2)?, depth + 1)?;
            face.outward = face.outward == reader.truth(id, record, 3)?;
            return Ok(face);
        }
        let record = reader.plain(id, &["ADVANCED_FACE", "FACE_SURFACE", "FACE"])?;
        let mut loops = Vec::new();
        for bound in reader.links(id, record, 1)? {
            let held = reader.plain(bound, &["FACE_BOUND", "FACE_OUTER_BOUND"])?;
            let forward = reader.truth(bound, held, 2)?;
            loops.extend(self.bound(reader.link(bound, held, 1)?, forward)?);
        }
        if &*record.name == "FACE" {
            // A flat face that does not say its plane; its first loop does.
            let surface = self.plane_of(id, &loops)?;
            return Ok(Face {
                id,
                surface: Arc::new(surface),
                outward: true,
                loops,
            });
        }
        let surface = reader.link(id, record, 2)?;
        let (surface, turned) = match self.surfaces.get(&surface) {
            Some(held) => held.clone(),
            None => {
                let read = reader.surface(surface, self.units, 0)?;
                self.surfaces.insert(surface, read.clone());
                read
            }
        };
        let surface = self.sheet(surface, &loops);
        Ok(Face {
            id,
            surface,
            outward: reader.truth(id, record, 3)? != turned,
            loops,
        })
    }

    /// The sheet a face lies on where a torus has two. Written plainly, as
    /// some programs do, only the outline says which.
    fn sheet(&self, surface: Arc<Surface>, loops: &[Loop]) -> Arc<Surface> {
        let Surface::Torus {
            frame,
            major,
            minor,
        } = *surface
        else {
            return surface;
        };
        if minor <= major {
            return surface;
        }
        let mut off = [0.0; 2];
        for bound in loops {
            let Loop::Edges(uses) = bound else { continue };
            for used in uses {
                for end in self.shape.edges[used.edge].ends {
                    let [x, y, z] = frame.local(self.shape.points[end]);
                    for (off, side) in off.iter_mut().zip([1.0, -1.0]) {
                        *off += ((side * x.hypot(y) - major).hypot(z) - minor).abs();
                    }
                }
            }
        }
        Arc::new(spindle(frame, major, minor, off[0] <= off[1]))
    }

    fn plane_of(&self, id: u64, loops: &[Loop]) -> Read<Surface> {
        let mut normal = [0.0; 3];
        let mut origin = [0.0; 3];
        if let Some(Loop::Edges(uses)) = loops.first() {
            for used in uses {
                let [mut a, mut b] = self.shape.edges[used.edge]
                    .ends
                    .map(|v| self.shape.points[v]);
                if !used.forward {
                    (a, b) = (b, a);
                }
                origin = a;
                normal = crate::math::add(normal, crate::math::cross(a, b));
            }
        }
        if length(normal) <= 0.0 {
            return Err(self.reader.wrong(id, "a face without an area"));
        }
        Ok(Surface::Plane(Frame::new(origin, Some(normal), None)))
    }

    /// A loop as the face runs around it; nothing for one of no length.
    fn bound(&mut self, id: u64, forward: bool) -> Read<Option<Loop>> {
        let reader = self.reader;
        let record = reader.plain(id, &["EDGE_LOOP", "VERTEX_LOOP", "POLY_LOOP"])?;
        let mut uses = Vec::new();
        match &*record.name {
            "VERTEX_LOOP" => {
                self.vertex(reader.link(id, record, 1)?)?;
                return Ok(Some(Loop::Point));
            }
            "POLY_LOOP" => {
                let mut points = Vec::new();
                for point in reader.links(id, record, 1)? {
                    points.push(self.corner(point)?);
                }
                points.dedup();
                while points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
                if points.len() < 3 {
                    return Ok(None);
                }
                for k in 0..points.len() {
                    let (a, b) = (points[k], points[(k + 1) % points.len()]);
                    let key = [a.min(b), a.max(b)];
                    let shape = &mut self.shape;
                    let edge = *self.straight.entry(key).or_insert_with(|| {
                        shape.edges.push(Edge {
                            ends: key,
                            curve: None,
                            span: [0.0, 1.0],
                        });
                        shape.edges.len() - 1
                    });
                    uses.push(Use {
                        edge,
                        forward: a == key[0],
                    });
                }
            }
            _ => {
                for used in reader.links(id, record, 1)? {
                    let oriented = reader.plain(used, &["ORIENTED_EDGE", "EDGE_CURVE"])?;
                    let (edge, forward) = if &*oriented.name == "EDGE_CURVE" {
                        (used, true)
                    } else {
                        (
                            reader.link(used, oriented, 3)?,
                            reader.truth(used, oriented, 4)?,
                        )
                    };
                    if let Some(edge) = self.edge(edge)? {
                        uses.push(Use { edge, forward });
                    }
                }
                if uses.is_empty() {
                    return Ok(None);
                }
                self.in_order(id, &mut uses)?;
            }
        }
        if !forward {
            uses.reverse();
            for used in &mut uses {
                used.forward = !used.forward;
            }
        }
        Ok(Some(Loop::Edges(uses)))
    }

    /// Checks that each edge starts where the one before ends.
    fn in_order(&self, id: u64, uses: &mut [Use]) -> Read<()> {
        let edges = &self.shape.edges;
        let ends = |used: &Use| {
            let [a, b] = edges[used.edge].ends;
            if used.forward { [a, b] } else { [b, a] }
        };
        let holds = |uses: &[Use]| {
            (0..uses.len()).all(|k| ends(&uses[k])[1] == ends(&uses[(k + 1) % uses.len()])[0])
        };
        if holds(uses) {
            return Ok(());
        }
        // Some writers give the edges in the right order but not the way
        // each is run.
        for first in [true, false] {
            let mut tried = uses.to_vec();
            tried[0].forward = first;
            for k in 1..tried.len() {
                let from = ends(&tried[k - 1])[1];
                tried[k].forward = edges[tried[k].edge].ends[0] == from;
            }
            if holds(&tried) {
                uses.copy_from_slice(&tried);
                return Ok(());
            }
        }
        Err(self
            .reader
            .wrong(id, "a loop whose edges do not follow one another"))
    }

    fn vertex(&mut self, id: u64) -> Read<usize> {
        if let Some(&held) = self.vertices.get(&id) {
            return Ok(held);
        }
        let record = self.reader.plain(id, &["VERTEX_POINT"])?;
        let point = self.reader.link(id, record, 1)?;
        let held = self.corner(point)?;
        self.vertices.insert(id, held);
        Ok(held)
    }

    /// A point as a vertex, one for each point of the file.
    fn corner(&mut self, id: u64) -> Read<usize> {
        if let Some(&held) = self.vertices.get(&id) {
            return Ok(held);
        }
        self.shape.points.push(self.reader.point(id, self.units)?);
        let held = self.shape.points.len() - 1;
        self.vertices.insert(id, held);
        Ok(held)
    }

    /// An edge by its number; nothing for one of no length.
    fn edge(&mut self, id: u64) -> Read<Option<usize>> {
        if let Some(&held) = self.edges.get(&id) {
            return Ok((held != usize::MAX).then_some(held));
        }
        let reader = self.reader;
        let record = reader.plain(id, &["EDGE_CURVE"])?;
        let ends = [
            self.vertex(reader.link(id, record, 1)?)?,
            self.vertex(reader.link(id, record, 2)?)?,
        ];
        let (curve, turned) = reader.curve(reader.link(id, record, 3)?, self.units, 0)?;
        let along = reader.truth(id, record, 4)? != turned;
        let [start, end] = ends.map(|v| self.shape.points[v]);
        let (first, off_first) = curve.locate(start);
        let (mut last, off_last) = curve.locate(end);
        let off = off_first.max(off_last);
        // A vertex a little off its curve is how files are; one that is not
        // on it at all is a file that is wrong.
        if off > 0.05 && off > 0.05 * distance(start, end) {
            return Err(reader.wrong(
                id,
                &format!("its ends are {off:.3} mm off the curve it runs along"),
            ));
        }
        let mut first = first;
        if let Some(period) = curve.period() {
            let near = 1e-9 * period;
            if along {
                if last <= first + near {
                    last += period;
                }
            } else if last >= first - near {
                last -= period;
            }
            // All of a closed curve starts at its own seam when the vertex
            // does, not a hair beside it.
            if ends[0] == ends[1]
                && let Some((from, to)) = curve.domain()
                && ((first - from).abs() < near || (first - to).abs() < near)
            {
                (first, last) = if along { (from, to) } else { (to, from) };
            }
        } else if ends[0] == ends[1] || first == last {
            // Nothing of the curve is between its ends.
            self.edges.insert(id, usize::MAX);
            return if ends[0] == ends[1] {
                Ok(None)
            } else {
                Err(reader.wrong(id, "two ends at one place of its curve"))
            };
        }
        self.shape.edges.push(Edge {
            ends,
            curve: Some(curve),
            span: [first, last],
        });
        let held = self.shape.edges.len() - 1;
        self.edges.insert(id, held);
        Ok(Some(held))
    }
}
