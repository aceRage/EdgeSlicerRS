//! "Measure" and "Assemble" (Gizmos/GLGizmoMeasure.cpp,
//! GLGizmoAssembly.cpp): what is under the pointer, what there is to
//! measure between two things picked, and the moves that put one part to
//! another (`edge_engine::measure`).
//!
//! The page keeps what was picked as the anchor it was given and hands it
//! back; where it is now is worked out here each time, so a pick stays on
//! its part through a move, a turn or an undo, and is said to be gone when
//! the part is.

use edge_engine::{
    Model,
    measure::{Anchor, FaceKind, Feature, Join, Pick, Span, Surfaces, Take, measure},
};
use serde_json::{Value, json};

use super::{
    Session,
    emboss::three,
    i18n::{fill, tr},
    needed, text, whole,
};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["measure_pick", "measure", "measure_edit"];

/// The most triangles of a face the page is sent to show; a larger one is
/// shown by its edges.
pub(super) const MOST_SHOWN: usize = 4000;

/// Plater.cpp `turn_off_auto_drop_after_lift`.
pub(super) const LIFTED: &str = "Auto-Drop is now off for \"%1%\", so it stays where %2% put it. Turn it back on from the right-click menu to put it on the bed.";

fn fail(why: impl std::fmt::Display) -> String {
    why.to_string()
}

pub(super) fn number(args: &Value, name: &str) -> Result<f64, String> {
    args.get(name)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("{name} was not given"))
}

/// What is looked for: "any" (corners, edges, circles, faces), "triangle"
/// or "curve".
fn pick_of(args: &Value) -> Result<Pick, String> {
    match text(args, "what").unwrap_or("any") {
        "any" => Ok(Pick::Any),
        "triangle" => Ok(Pick::Triangle),
        "curve" => Ok(Pick::CURVE),
        other => Err(format!("there is no picking {other}")),
    }
}

fn take_of(args: &Value) -> Result<Take, String> {
    match text(args, "take").unwrap_or("feature") {
        "feature" => Ok(Take::Feature),
        "point" => Ok(Take::Point),
        "centre" => Ok(Take::Centre),
        other => Err(format!("there is no taking {other}")),
    }
}

pub(super) fn anchor_json(anchor: &Anchor) -> Value {
    json!({
        "copy": anchor.copy,
        "part": anchor.part,
        "triangle": anchor.triangle,
        "weights": anchor.weights,
        "snap": anchor.snap,
        "what": match anchor.what {
            Pick::Any => "any",
            Pick::Triangle => "triangle",
            Pick::Curve { .. } => "curve",
        },
        "take": match anchor.take {
            Take::Feature => "feature",
            Take::Point => "point",
            Take::Centre => "centre",
        },
        "triangles": anchor.triangles,
    })
}

pub(super) fn anchor_of(args: &Value, name: &str) -> Result<Anchor, String> {
    let of = args
        .get(name)
        .filter(|of| of.is_object())
        .ok_or_else(|| format!("{name} was not given"))?;
    Ok(Anchor {
        copy: whole(of, "copy")?,
        part: whole(of, "part")?,
        triangle: u32::try_from(whole(of, "triangle")?).map_err(fail)?,
        weights: three(of, "weights")?,
        snap: number(of, "snap")?,
        what: pick_of(of)?,
        take: take_of(of)?,
        triangles: usize::try_from(whole(of, "triangles")?).map_err(fail)?,
    })
}

fn span_json(span: Span) -> Value {
    json!({ "length": span.length, "from": span.from, "to": span.to })
}

impl Session {
    pub(super) fn measure_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "measure_pick" => self.measure_pick(args),
            "measure" => self.measure_between(args),
            "measure_edit" => self.measure_edit(args),
            other => Err(format!("there is no command {other}")),
        }
    }

    /// `measure_pick { origin, direction, snap, grow, what, take }`: the
    /// feature a line of sight meets, for corners and edges within `snap`
    /// mm and `grow` mm more for each mm along the line (a view in
    /// perspective). `{ hit: null }`, or its `anchor` and what it `is`.
    fn measure_pick(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (origin, direction) = (three(args, "origin")?, three(args, "direction")?);
        let (snap, grow) = (number(args, "snap")?, number(args, "grow").unwrap_or(0.0));
        let (what, take) = (pick_of(args)?, take_of(args)?);
        let bed = stage.bed();
        let Some(file) = &stage.file else {
            return Ok(json!({ "project": stage.id, "hit": null }));
        };
        let near = |t: f64| (snap + grow * t).max(0.0);
        let hit = file.model.measure_hit(
            bed.as_ref(),
            &self.surfaces,
            origin,
            direction,
            &near,
            what,
            take,
        );
        Ok(json!({
            "project": stage.id,
            "hit": hit.map(|(anchor, feature)| json!({
                "anchor": anchor_json(&anchor),
                "is": self.feature_json(&file.model, bed.as_ref(), &anchor, &feature),
            })),
        }))
    }

    /// A feature as the page shows it.
    fn feature_json(
        &self,
        model: &Model,
        bed: Option<&edge_engine::Bed>,
        anchor: &Anchor,
        feature: &Feature,
    ) -> Value {
        let mut out = match feature {
            Feature::Point(at) => json!({ "kind": "point", "at": at }),
            Feature::Edge(edge, centre) => json!({
                "kind": "edge",
                "edge": edge,
                "length": edge_engine::measure::distance(edge[0], edge[1]),
                "centre": centre,
            }),
            Feature::Circle {
                centre,
                normal,
                radius,
            } => {
                json!({ "kind": "circle", "centre": centre, "normal": normal, "radius": radius })
            }
            Feature::Face(face) => {
                let shown = (face.triangles.len() <= MOST_SHOWN)
                    .then(|| model.measure_triangles(bed, anchor, &face.triangles).ok())
                    .flatten();
                json!({
                    "kind": match face.kind {
                        FaceKind::Flat => "plane",
                        FaceKind::Triangle => "triangle",
                        FaceKind::Curve => "curve",
                    },
                    "at": face.centre,
                    "normal": face.normal,
                    "edges": face.edges,
                    "triangles": shown,
                })
            }
        };
        // Which feature the point or centre taken is of.
        if anchor.take != Take::Feature {
            let mut whole = anchor.clone();
            whole.take = Take::Feature;
            let of = model.measure_feature(bed, &self.surfaces, &whole).ok();
            out["of"] = of.map_or(Value::Null, |of| self.feature_json(model, bed, &whole, &of));
        }
        out
    }

    /// `measure { first, second }`: what the anchors (or the one) stand
    /// for now, null for one whose part is gone, and what there is between
    /// them.
    fn measure_between(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let model = stage.file.as_ref().map(|file| &file.model);
        let is = |name: &str| -> Result<Option<(Anchor, Feature)>, String> {
            if args.get(name).is_none_or(Value::is_null) {
                return Ok(None);
            }
            let anchor = anchor_of(args, name)?;
            Ok(model
                .and_then(|model| {
                    model
                        .measure_feature(bed.as_ref(), &self.surfaces, &anchor)
                        .ok()
                })
                .map(|feature| (anchor, feature)))
        };
        let (first, second) = (is("first")?, is("second")?);
        let shown = |of: &Option<(Anchor, Feature)>| match (of, model) {
            (Some((anchor, feature)), Some(model)) => {
                self.feature_json(model, bed.as_ref(), anchor, feature)
            }
            _ => Value::Null,
        };
        let between = first.as_ref().zip(second.as_ref()).map(|(a, b)| {
            let is = measure(&a.1, &b.1);
            let faces = a.1.facing().zip(b.1.facing());
            // Between vertices and the middles of circles.
            let points = (a.1.point().zip(b.1.point()))
                .map(|(from, to)| -> [f64; 3] { std::array::from_fn(|k| to[k] - from[k]) });
            let along = faces
                .filter(|(a, b)| edge_engine::measure::parallel(a.0, b.0))
                .map(|(a, b)| edge_engine::measure::in_front(a, b.1));
            json!({
                "angle": is.angle.map(|angle| json!({
                    "angle": angle.angle.to_degrees(),
                    "centre": angle.centre,
                    "edges": angle.edges,
                    "radius": angle.radius,
                })),
                "plain": is.plain.map(span_json),
                "direct": is.direct.map(span_json),
                "differ": is.both_differ(),
                "axes": is.axes,
                // How the two may be put together: within one object the
                // part is moved, else the copy.
                "one_part": (a.0.copy, a.0.part) == (b.0.copy, b.0.part),
                "one_copy": a.0.copy == b.0.copy,
                "faces": faces.is_some(),
                "points": points,
                "parallel": along.is_some(),
                "apart": along,
            })
        });
        Ok(json!({
            "project": stage.id,
            "first": shown(&first),
            "second": shown(&second),
            "between": between,
        }))
    }

    /// `measure_edit { op, first, second, … }`, one step of the history:
    /// "scale" (`by`; the copy the first is on), "parallel", "centres",
    /// "fit", "flip", "points", "spin" and "orbit" (`degrees`), "along" and "apart" (`mm`),
    /// "axes" (`to`: from the first to the second).
    fn measure_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let mut model = match &stage.file {
            Some(file) => file.model.clone(),
            None => return Err("the project is empty: it has no objects".into()),
        };
        let first = anchor_of(args, "first")?;
        // The step is named by the button's words, not by the snapshot's
        // own ("RotateThenMoveInMeasure"), which the reference shows.
        let angle = || number(args, "degrees").map(f64::to_radians);
        let (name, how) = match needed(args, "op")? {
            "scale" => {
                model
                    .measure_scale(bed.as_ref(), first.copy, number(args, "by")?)
                    .map_err(fail)?;
                ("Scale", None)
            }
            "parallel" => ("Parallel", Some(Join::Parallel)),
            "centres" => ("Center coincidence", Some(Join::Centres)),
            "fit" => ("Auto-fit", Some(Join::Fit)),
            "flip" => ("Flip by Face 2", Some(Join::Flip)),
            "points" => ("Coincide points", Some(Join::Points)),
            "spin" => ("Rotate (Part)", Some(Join::Spin(angle()?))),
            "orbit" => ("Orbit", Some(Join::Orbit(angle()?))),
            "along" => ("Offset", Some(Join::Along(number(args, "mm")?))),
            "apart" => ("Parallel distance", Some(Join::Apart(number(args, "mm")?))),
            "axes" => ("Distance", Some(Join::Axes(three(args, "to")?))),
            other => return Err(format!("there is no way {other} to put parts together")),
        };
        let mut note = None;
        if let Some(how) = how {
            let second = anchor_of(args, "second")?;
            let lifted = model
                .measure_join(bed.as_ref(), &self.surfaces, &first, &second, how)
                .map_err(fail)?;
            if lifted {
                note = (model.objects().iter())
                    .find(|object| object.copies().iter().any(|copy| copy.id() == second.copy))
                    .map(|object| fill(&tr(LIFTED), &[&object.name(), &tr("Assemble")]));
            }
        }
        let merge = args.get("merge").and_then(Value::as_bool) == Some(true);
        let mut answer = self.embossed(&stage, model, name, merge, None, None)?;
        if let Some(note) = note {
            answer["note"] = json!(note);
        }
        Ok(answer)
    }
}

/// What the session keeps for it.
pub(super) type Known = Surfaces;

#[cfg(test)]
mod tests;
