//! Solids written as another file has them: its own entities by new numbers,
//! turned and moved, in its own unit. What is given there twice, a curve in
//! space and on its surfaces, is written once, as it was read. Of the texts of
//! that file none is passed on; they name things, and may name people and
//! places.

use std::io::{self, Write};

use rustc_hash::FxHashMap;

use super::{DIRECTION, File, Real, WriteError, check};
use crate::exact::Exact;
use crate::math::{Frame, P3, Placement, add, cross, length, times, unit};
use crate::part21::{Data, Instance, Value};
use crate::shape::{Reader, Units};

/// The entities a solid is made of that are known here to hold nothing else;
/// one of any other name might be anything. A ring that crosses itself is not
/// among them: Open CASCADE makes another body of it.
const SPACE: [&str; 64] = [
    "ADVANCED_FACE",
    "AXIS1_PLACEMENT",
    "AXIS2_PLACEMENT_3D",
    "BEZIER_CURVE",
    "BEZIER_SURFACE",
    "BOUNDED_CURVE",
    "BOUNDED_SURFACE",
    "BREP_WITH_VOIDS",
    "B_SPLINE_CURVE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "B_SPLINE_SURFACE",
    "B_SPLINE_SURFACE_WITH_KNOTS",
    "CARTESIAN_POINT",
    "CIRCLE",
    "CLOSED_SHELL",
    "COMPOSITE_CURVE",
    "COMPOSITE_CURVE_SEGMENT",
    "CONICAL_SURFACE",
    "CONNECTED_FACE_SET",
    "CURVE",
    "CYLINDRICAL_SURFACE",
    "DIRECTION",
    "EDGE",
    "EDGE_CURVE",
    "EDGE_LOOP",
    "ELLIPSE",
    "FACETED_BREP",
    "FACE_BOUND",
    "FACE_OUTER_BOUND",
    "FACE_SURFACE",
    "GEOMETRIC_REPRESENTATION_ITEM",
    "HYPERBOLA",
    "INTERSECTION_CURVE",
    "LINE",
    "LOOP",
    "MANIFOLD_SOLID_BREP",
    "OFFSET_CURVE_3D",
    "OFFSET_SURFACE",
    "ORIENTED_CLOSED_SHELL",
    "ORIENTED_EDGE",
    "ORIENTED_FACE",
    "PARABOLA",
    "PCURVE",
    "PLANE",
    "POLYLINE",
    "POLY_LOOP",
    "QUASI_UNIFORM_CURVE",
    "QUASI_UNIFORM_SURFACE",
    "RATIONAL_B_SPLINE_CURVE",
    "RATIONAL_B_SPLINE_SURFACE",
    "RECTANGULAR_TRIMMED_SURFACE",
    "REPRESENTATION_ITEM",
    "SEAM_CURVE",
    "SPHERICAL_SURFACE",
    "SURFACE",
    "SURFACE_CURVE",
    "SURFACE_OF_LINEAR_EXTRUSION",
    "SURFACE_OF_REVOLUTION",
    "TOPOLOGICAL_REPRESENTATION_ITEM",
    "TOROIDAL_SURFACE",
    "TRIMMED_CURVE",
    "VECTOR",
    "VERTEX_LOOP",
    "VERTEX_POINT",
];

/// Those of a curve drawn on a surface, in the parameters of that.
const DRAWN: [&str; 21] = [
    "AXIS2_PLACEMENT_2D",
    "BEZIER_CURVE",
    "BOUNDED_CURVE",
    "B_SPLINE_CURVE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "CARTESIAN_POINT",
    "CIRCLE",
    "CURVE",
    "DEFINITIONAL_REPRESENTATION",
    "DIRECTION",
    "ELLIPSE",
    "GEOMETRIC_REPRESENTATION_ITEM",
    "HYPERBOLA",
    "LINE",
    "PARABOLA",
    "POLYLINE",
    "QUASI_UNIFORM_CURVE",
    "RATIONAL_B_SPLINE_CURVE",
    "REPRESENTATION_ITEM",
    "TRIMMED_CURVE",
    "VECTOR",
];

const MEASURES: [&str; 4] = [
    "LENGTH_MEASURE",
    "PARAMETER_VALUE",
    "PLANE_ANGLE_MEASURE",
    "POSITIVE_LENGTH_MEASURE",
];

pub const UNKNOWN: &str = "its source has entities that cannot be passed on";

/// An entity to pass on, and how.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    id: u64,
    how: How,
}

#[derive(Clone, Copy, Debug)]
enum How {
    AsIs,
    /// A point or a direction, which is turned.
    Point,
    Direction,
    /// An axis or axes that leave something out, which would be taken from
    /// the file's own axes and not turn with the rest.
    Axes,
    /// A curve given in space and on its surfaces too: the one in space,
    /// which is the one that is read here.
    Curve,
    /// What is drawn in the space of a surface's parameters.
    Drawn,
}

/// The curves that are given more than once.
const TWICE: [&str; 3] = ["INTERSECTION_CURVE", "SEAM_CURVE", "SURFACE_CURVE"];

/// The references of an instance, in its order.
fn links(found: &Instance) -> Result<Vec<u64>, &'static str> {
    fn of(value: &Value, star: bool, links: &mut Vec<u64>) -> bool {
        match value {
            Value::Ref(id) => links.push(*id),
            Value::List(held) => return held.iter().all(|value| of(value, star, links)),
            Value::Typed(name, held) => {
                return MEASURES.contains(&&**name)
                    && matches!(held[..], [Value::Int(_) | Value::Real(_)]);
            }
            // Bits are read as this, and are not known any more.
            Value::Derived => return star,
            _ => {}
        }
        true
    }
    let mut links = Vec::new();
    for record in &found.records {
        // The one context is written anew.
        let values = match &*record.name {
            "DEFINITIONAL_REPRESENTATION" => record.values.get(..2).unwrap_or(&[]),
            name if TWICE.contains(&name) => record.values.get(1..2).unwrap_or(&[]),
            _ => &record.values[..],
        };
        let star = record.name.starts_with("ORIENTED_");
        if !values.iter().all(|value| of(value, star, &mut links)) {
            return Err(UNKNOWN);
        }
    }
    Ok(links)
}

/// Whether what an entity of a solid names is of the kind it has to be. This
/// reader takes a point where a vertex belongs; others do not.
fn fits(of: &Instance, named: &Instance) -> bool {
    let is = |kinds: &[&str]| (named.records.iter()).any(|held| kinds.contains(&&*held.name));
    (of.records.iter()).all(|record| match &*record.name {
        "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" | "FACETED_BREP" | "ORIENTED_CLOSED_SHELL" => {
            is(&["CLOSED_SHELL", "ORIENTED_CLOSED_SHELL"])
        }
        "CLOSED_SHELL" => is(&["ADVANCED_FACE", "FACE_SURFACE", "ORIENTED_FACE"]),
        "ORIENTED_FACE" => is(&["ADVANCED_FACE", "FACE_SURFACE"]),
        "FACE_BOUND" | "FACE_OUTER_BOUND" => is(&["EDGE_LOOP", "POLY_LOOP", "VERTEX_LOOP"]),
        "EDGE_LOOP" => is(&["ORIENTED_EDGE"]),
        "ORIENTED_EDGE" => is(&["EDGE_CURVE"]),
        "VERTEX_LOOP" => is(&["VERTEX_POINT"]),
        "EDGE_CURVE" => !is(&[
            "CARTESIAN_POINT",
            "DIRECTION",
            "VECTOR",
            "AXIS2_PLACEMENT_3D",
        ]),
        "VERTEX_POINT" | "POLY_LOOP" | "POLYLINE" => is(&["CARTESIAN_POINT"]),
        "LINE" => is(&["CARTESIAN_POINT", "VECTOR"]),
        "VECTOR" => is(&["DIRECTION"]),
        "AXIS1_PLACEMENT" | "AXIS2_PLACEMENT_3D" => is(&["CARTESIAN_POINT", "DIRECTION"]),
        "CIRCLE"
        | "ELLIPSE"
        | "HYPERBOLA"
        | "PARABOLA"
        | "PLANE"
        | "CYLINDRICAL_SURFACE"
        | "CONICAL_SURFACE"
        | "SPHERICAL_SURFACE"
        | "TOROIDAL_SURFACE" => is(&["AXIS2_PLACEMENT_3D"]),
        _ => true,
    })
}

/// Everything a solid is made of, what an entity names before itself.
pub fn kept(data: &Data, solid: u64) -> Result<Vec<Kept>, &'static str> {
    let reader = Reader { data };
    let mut kept = Vec::new();
    // Whether it is drawn on a surface, and whether it is done.
    let mut seen: FxHashMap<u64, (bool, bool)> = FxHashMap::default();
    let mut waiting = vec![(solid, false, false)];
    while let Some((id, drawn, back)) = waiting.pop() {
        let found = reader.get(id).map_err(|_| UNKNOWN)?;
        if back {
            seen.insert(id, (drawn, true));
            kept.push(Kept {
                id,
                how: how(&reader, id, found, drawn).ok_or(UNKNOWN)?,
            });
            continue;
        }
        let drawn = drawn || found.record("DEFINITIONAL_REPRESENTATION").is_some();
        match seen.get(&id) {
            Some(&(before, true)) if before == drawn => continue,
            // In itself, or in space and on a surface at once.
            Some(_) => return Err(UNKNOWN),
            None => {}
        }
        let known: &[&str] = if drawn { &DRAWN } else { &SPACE };
        if !(found.records.iter()).all(|record| known.contains(&&*record.name)) {
            return Err(UNKNOWN);
        }
        seen.insert(id, (drawn, false));
        waiting.push((id, drawn, true));
        // One named twice would be found waiting in itself.
        let mut links = links(found)?;
        links.sort_unstable();
        links.dedup();
        for link in links {
            if !drawn && !reader.get(link).is_ok_and(|named| fits(found, named)) {
                return Err(UNKNOWN);
            }
            if !matches!(seen.get(&link), Some((_, true))) {
                waiting.push((link, drawn, false));
            }
        }
    }
    Ok(kept)
}

/// Whether no stretch between the knots of a spline is lost beside another:
/// Open CASCADE goes over a stretch of 1e9 for minutes.
fn even(found: &Instance) -> bool {
    let knots = (found.records.iter()).filter(|record| record.name.ends_with("_WITH_KNOTS"));
    let mut lists = knots.flat_map(|record| record.values.iter().filter_map(Value::list));
    lists.all(|list| {
        let knots: Vec<f64> = list.iter().filter_map(Value::number).collect();
        let steps = || (knots.windows(2).map(|two| (two[1] - two[0]).abs())).filter(|by| *by > 0.0);
        steps().fold(0.0, f64::max) <= 1e7 * steps().fold(f64::MAX, f64::min)
    })
}

/// Whether the degrees of a spline, and how often each knot counts, are
/// written as whole numbers. Here "1." is read as one too.
fn whole(found: &Instance) -> bool {
    let whole = |value: &Value| matches!(value, Value::Int(_));
    let splines = (found.records.iter()).filter(|record| record.name.starts_with("B_SPLINE_"));
    splines.into_iter().all(|record| {
        let degrees = record.values.iter().filter(|v| v.number().is_some());
        let numbers: Vec<&[Value]> = (record.values.iter().filter_map(Value::list))
            .filter(|list| list.iter().all(|value| value.number().is_some()))
            .collect();
        let often = &numbers[..numbers.len() / 2];
        degrees.into_iter().all(whole) && often.iter().all(|list| list.iter().all(whole))
    })
}

fn how(reader: &Reader, id: u64, found: &Instance, drawn: bool) -> Option<How> {
    let record = &found.records[0];
    if !even(found) || !whole(found) {
        return None;
    }
    let triple = |link: &Value| -> Option<P3> {
        let found = reader.get(link.reference()?).ok()?;
        let values = found.record("DIRECTION")?.values.get(1)?.list()?;
        let [x, y, z] = values else { return None };
        Some([x.number()?, y.number()?, z.number()?])
    };
    Some(match &*record.name {
        "DEFINITIONAL_REPRESENTATION" => How::Drawn,
        name if TWICE.contains(&name) => {
            record.values.get(1)?.reference()?;
            How::Curve
        }
        "CARTESIAN_POINT" | "DIRECTION" => {
            let many = record.values.get(1)?.list()?;
            many.iter()
                .all(|value| value.number().is_some())
                .then_some(())?;
            match (drawn, many.len(), &*record.name) {
                (true, 2, _) => How::AsIs,
                (false, 3, "DIRECTION") => How::Direction,
                (false, 3, _) => How::Point,
                _ => return None,
            }
        }
        // The same, as some programs write it.
        "TOROIDAL_SURFACE" => {
            let [major, minor] = [2, 3].map(|at| record.values.get(at)?.number());
            (minor? <= major?).then_some(How::AsIs)?
        }
        "AXIS1_PLACEMENT" if triple(record.values.get(2)?).is_none() => How::Axes,
        "AXIS2_PLACEMENT_3D" => {
            let axis = record.values.get(2).and_then(triple);
            let side = record.values.get(3).and_then(triple);
            match (axis, side) {
                (Some(axis), Some(side))
                    if length(cross(side, axis)) > 1e-9 * length(side) * length(axis) =>
                {
                    How::AsIs
                }
                _ => {
                    reader.frame(id, Units::PLAIN).ok()?;
                    How::Axes
                }
            }
        }
        _ => How::AsIs,
    })
}

impl<W: Write> File<W> {
    /// The solids of a part, and the context they are in.
    pub(super) fn passed(
        &mut self,
        exact: &Exact,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(Vec<u32>, u32), WriteError> {
        let space = self.space(exact.units, exact.precise)?;
        let mut solids = Vec::new();
        for (kept, place) in &exact.solids {
            check(stop)?;
            let place = Placement {
                offset: times(place.offset, 1.0 / exact.units.length),
                ..*place
            };
            solids.push(self.solid(exact.data, kept, &place)?);
        }
        Ok((solids, space))
    }

    fn solid(&mut self, data: &Data, kept: &[Kept], place: &Placement) -> io::Result<u32> {
        let mut now: FxHashMap<u64, u32> = FxHashMap::default();
        now.reserve(kept.len());
        let still = *place == Placement::HOME;
        let turn = |by: P3| {
            let [x, y, z] = place.columns;
            add(add(times(x, by[0]), times(y, by[1])), times(z, by[2]))
        };
        let reader = Reader { data };
        for &Kept { id, how } in kept {
            let found = &data.instances[&id];
            let record = &found.records[0];
            let triple = || -> Option<P3> {
                let values = record.values.get(1)?.list()?;
                (values
                    .iter()
                    .map(Value::number)
                    .collect::<Option<Vec<_>>>()?)
                .try_into()
                .ok()
            };
            let new = match (how, triple()) {
                (How::Point, Some(at)) if !still => {
                    let [x, y, z] = add(turn(at), place.offset).map(|v| Real(v, DIRECTION));
                    self.add(format_args!("CARTESIAN_POINT('',({x},{y},{z}))"))?
                }
                (How::Direction, Some(at)) if !still => {
                    let way = turn(unit(at).unwrap_or(at));
                    let [x, y, z] = way.map(|v| Real(v, DIRECTION));
                    self.add(format_args!("DIRECTION('',({x},{y},{z}))"))?
                }
                (How::Axes, _) => {
                    let frame = reader.frame(id, Units::PLAIN);
                    let Frame { x, z, .. } = frame.map_err(io::Error::other)?;
                    let [x, z] = [x, z].map(|way| turn(way).map(|v| Real(v, DIRECTION)));
                    let name = &record.name;
                    let origin = record.values.get(1).and_then(Value::reference);
                    let origin = origin.map_or(0, |origin| now[&origin]);
                    let [a, b, c] = z;
                    let axis = self.add(format_args!("DIRECTION('',({a},{b},{c}))"))?;
                    if name.starts_with("AXIS1") {
                        self.add(format_args!("{name}('',#{origin},#{axis})"))?
                    } else {
                        let [a, b, c] = x;
                        let side = self.add(format_args!("DIRECTION('',({a},{b},{c}))"))?;
                        self.add(format_args!("{name}('',#{origin},#{axis},#{side})"))?
                    }
                }
                (How::Curve, _) => now[&record.values[1].reference().unwrap_or(id)],
                (How::Drawn, _) => {
                    let flat = self.flat()?;
                    let curve = Said(&record.values[1], &now);
                    self.add(format_args!("{}('',{curve},#{flat})", record.name))?
                }
                _ => self.add(format_args!("{}", Whole(found, &now)))?,
            };
            now.insert(id, new);
        }
        // The solid itself comes last.
        Ok(self.at)
    }

    /// The space curves on surfaces are drawn in.
    fn flat(&mut self) -> io::Result<u32> {
        if let Some(flat) = self.flat {
            return Ok(flat);
        }
        let flat = self.add(format_args!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(2)PARAMETRIC_REPRESENTATION_CONTEXT()\
             REPRESENTATION_CONTEXT('2D SPACE',''))"
        ))?;
        self.flat = Some(flat);
        Ok(flat)
    }

    /// A context in the units of a source, as exact as that is.
    fn space(&mut self, units: Units, precise: Option<f64>) -> io::Result<u32> {
        let precise = precise.unwrap_or(1e-4) / units.length;
        let key = [units.length, units.angle, precise].map(f64::to_bits);
        if let Some(held) = self.spaces.get(&key) {
            return Ok(*held);
        }
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b;
        let si = [
            (1e-3, ".MICRO."),
            (1.0, ".MILLI."),
            (10.0, ".CENTI."),
            (100.0, ".DECI."),
            (1e3, "$"),
            (1e6, ".KILO."),
        ];
        let long = if let Some((_, prefix)) = si.iter().find(|(mm, _)| near(units.length, *mm)) {
            self.add(format_args!(
                "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT({prefix},.METRE.))"
            ))?
        } else {
            let mm = self.add(format_args!(
                "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))"
            ))?;
            let size = self.add(format_args!(
                "LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{mm})",
                Real(units.length, DIRECTION)
            ))?;
            let name = match units.length {
                inch if near(inch, 25.4) => "INCH",
                foot if near(foot, 304.8) => "FOOT",
                _ => "UNIT",
            };
            let kinds = self.add(format_args!("DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.)"))?;
            self.add(format_args!(
                "(CONVERSION_BASED_UNIT('{name}',#{size})LENGTH_UNIT()NAMED_UNIT(#{kinds}))"
            ))?
        };
        let radian = self.add(format_args!(
            "(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))"
        ))?;
        let angle = if near(units.angle, 1.0) {
            radian
        } else {
            let size = self.add(format_args!(
                "PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE({}),#{radian})",
                Real(units.angle, 1e17)
            ))?;
            let kinds = self.add(format_args!("DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.)"))?;
            self.add(format_args!(
                "(CONVERSION_BASED_UNIT('DEGREE',#{size})NAMED_UNIT(#{kinds})PLANE_ANGLE_UNIT())"
            ))?
        };
        let steradian = self.add(format_args!(
            "(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())"
        ))?;
        let space = self.space_of([long, angle, steradian], Real(precise, 1e17))?;
        self.spaces.insert(key, space);
        Ok(space)
    }
}

/// An instance with the numbers its references have now.
struct Whole<'a>(&'a Instance, &'a FxHashMap<u64, u32>);

impl std::fmt::Display for Whole<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let records = &self.0.records;
        let many = records.len() > 1;
        if many {
            f.write_str("(")?;
        }
        for record in records {
            write!(f, "{}", record.name)?;
            list(f, &record.values, self.1)?;
        }
        if many {
            f.write_str(")")?;
        }
        Ok(())
    }
}

fn list(
    f: &mut std::fmt::Formatter<'_>,
    values: &[Value],
    now: &FxHashMap<u64, u32>,
) -> std::fmt::Result {
    f.write_str("(")?;
    for (k, value) in values.iter().enumerate() {
        match k {
            0 => {}
            // A part of a file's line may not be too long.
            _ if k % 8 == 0 => f.write_str(",\n")?,
            _ => f.write_str(",")?,
        }
        write!(f, "{}", Said(value, now))?;
    }
    f.write_str(")")
}

struct Said<'a>(&'a Value, &'a FxHashMap<u64, u32>);

impl std::fmt::Display for Said<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Value::None => f.write_str("$"),
            Value::Derived => f.write_str("*"),
            Value::Int(whole) => write!(f, "{whole}"),
            Value::Real(real) => super::real(f, *real),
            Value::Text(_) => f.write_str("''"),
            Value::Enum(word) => write!(f, ".{word}."),
            Value::Ref(id) => write!(f, "#{}", self.1[id]),
            Value::List(held) => list(f, held, self.1),
            Value::Typed(name, held) => {
                f.write_str(name)?;
                list(f, held, self.1)
            }
        }
    }
}
