//! "Split to fit the printer..." (Gizmos/GLGizmoSplitToFit.cpp,
//! Jobs/SplitToFitJob.cpp): what the tool was last asked for, the plan it
//! shows, what a click on the plan points at, and the split itself.
//!
//! A plan is made by one call that holds on until it is done
//! (`split_fit_plan`); one asked for later calls it off, as the gizmo's
//! planner is restarted, and it answers "stopped". The last plan is kept
//! here, to be carried out (`split_fit_apply`) as it was shown, as one step
//! of the history, "Split to Fit"; meanwhile `mesh_progress` says how far
//! it has got and `mesh_cancel` calls it off. A plan is carried out only
//! while the model is still the one it was made of.
//!
//! Differs on purpose: a warning that is more than a remark is told by
//! `level`, and where it is by a box, so the page needs no rules of its own.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use edge_engine::{
    Mesh, SplitWatch, printer_volume,
    split::{
        self, Adjusted, Box3, DowelKind, DowelShape, LARGEST_GRID, LabelStyle, Layout,
        ManualRefusal, ManualSite, Options, PickTarget, PinnedPlane, Plan, Warning,
    },
    split_plan,
};
use serde_json::{Value, json};

use super::{
    File, Session,
    edit::push_step,
    i18n::{fill, tr, trn},
    lock, whole,
};

/// The calls answered here.
pub(super) const JSON: [&str; 5] = [
    "split_fit_options",
    "split_fit_plan",
    "split_fit_stop",
    "split_fit_pick",
    "split_fit_apply",
];

/// The step a split is in the history.
const STEP: &str = "Split to Fit";

/// How much more of the plates the parts take than their boxes.
const ROOM: f64 = 1.3;

/// The plan under way, and the last one made.
#[derive(Default)]
pub(super) struct Jobs {
    /// How many have been asked for: the number of the latest.
    asked: u64,
    stop: Arc<AtomicBool>,
    /// The mesh last planned on, for the next plan of the same copy.
    mesh: Option<(Arc<File>, u64, Arc<Mesh>)>,
    done: Option<Arc<Held>>,
}

struct Held {
    id: u64,
    project: u32,
    file: Arc<File>,
    copy: u64,
    choice: Choice,
    plan: Plan,
}

/// What the tool's panel sets.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    margin_xy: f64,
    margin_z: f64,
    /// "Keep to the area both nozzles reach".
    reach: bool,
    plan: Options,
    lay_flat: bool,
    loose_apart: bool,
}

impl Default for Choice {
    /// `SplitOptions` as the gizmo starts them.
    fn default() -> Self {
        let mut plan = Options {
            adjust: true,
            ..Options::default()
        };
        plan.dowels.enabled = true;
        plan.labels.enabled = true;
        Self {
            margin_xy: 5.0,
            margin_z: 5.0,
            reach: false,
            plan,
            lay_flat: true,
            loose_apart: false,
        }
    }
}

const SHAPES: [(DowelShape, &str); 4] = [
    (DowelShape::Round, "round"),
    (DowelShape::Square, "square"),
    (DowelShape::Hexagon, "hexagon"),
    (DowelShape::Triangle, "triangle"),
];
const STYLES: [(LabelStyle, &str); 3] = [
    (LabelStyle::Code, "code"),
    (LabelStyle::Number, "number"),
    (LabelStyle::Pattern, "dots"),
];

fn name_of<T: PartialEq>(names: &[(T, &'static str)], one: &T) -> &'static str {
    let at = names.iter().find(|(each, _)| each == one);
    at.map_or("", |(_, name)| name)
}

fn named<T: Clone>(names: &[(T, &str)], name: &str, held: &mut T) {
    if let Some((one, _)) = names.iter().find(|(_, each)| *each == name) {
        *held = one.clone();
    }
}

impl Choice {
    /// With the panel's `values`, each held to its field's limits.
    fn with(mut self, values: &Value) -> Self {
        let number = |from: &Value, key: &str, held: &mut f64, least: f64, most: f64| {
            if let Some(x) = from.get(key).and_then(Value::as_f64) {
                *held = x.clamp(least, most);
            }
        };
        let flag = |from: &Value, key: &str, held: &mut bool| {
            if let Some(on) = from.get(key).and_then(Value::as_bool) {
                *held = on;
            }
        };
        let text = |from: &Value, key: &str| {
            let text = from.get(key).and_then(Value::as_str);
            text.unwrap_or_default().to_owned()
        };
        number(values, "margin_xy", &mut self.margin_xy, 0.0, 100.0);
        number(values, "margin_z", &mut self.margin_z, 0.0, 100.0);
        flag(values, "reach", &mut self.reach);
        flag(values, "lay_flat", &mut self.lay_flat);
        flag(values, "loose_apart", &mut self.loose_apart);
        let plan = &mut self.plan;
        if let Some(axes) = values.get("axes").and_then(Value::as_array) {
            for (held, axis) in plan.axes.iter_mut().zip(axes) {
                *held = axis.as_bool().unwrap_or(true);
            }
        }
        match text(values, "layout").as_str() {
            "full" => plan.layout = Layout::FullSizeFirst,
            "even" => plan.layout = Layout::Even,
            _ => {}
        }
        number(values, "least", &mut plan.least_thickness, 1.0, 100.0);
        flag(values, "adjust", &mut plan.adjust);
        number(values, "adjust_limit", &mut plan.adjust_limit, 1.0, 50.0);
        flag(values, "discard", &mut plan.discard_small);
        let mut small = plan.small_volume / 1000.0;
        number(values, "small", &mut small, 0.01, 1000.0);
        plan.small_volume = small * 1000.0;

        let from = values.get("dowels").unwrap_or(&Value::Null);
        let dowels = &mut plan.dowels;
        flag(from, "enabled", &mut dowels.enabled);
        match text(from, "type").as_str() {
            "pin" => dowels.kind = DowelKind::Pin,
            "dowel" => dowels.kind = DowelKind::Dowel,
            _ => {}
        }
        named(&SHAPES, &text(from, "shape"), &mut dowels.shape);
        number(from, "diameter", &mut dowels.diameter, 2.0, 30.0);
        number(from, "length", &mut dowels.length, 4.0, 100.0);
        if let Some(most) = from.get("most").and_then(Value::as_u64) {
            dowels.most = usize::try_from(most).unwrap_or(20).clamp(1, 20);
        }
        number(from, "wall", &mut dowels.wall_margin, 0.5, 30.0);
        number(from, "spacing", &mut dowels.spacing, 2.0, 200.0);
        number(from, "tolerance", &mut dowels.tolerance, 0.0, 1.0);
        flag(from, "scale_down", &mut dowels.scale_down);

        let from = values.get("labels").unwrap_or(&Value::Null);
        let labels = &mut plan.labels;
        flag(from, "enabled", &mut labels.enabled);
        named(&STYLES, &text(from, "style"), &mut labels.style);
        number(from, "height", &mut labels.height, 4.0, 30.0);
        number(from, "depth", &mut labels.depth, 0.2, 3.0);

        let list = |key: &str| {
            let list = values.get(key).and_then(Value::as_array);
            list.cloned().unwrap_or_default()
        };
        let place = |from: &Value| {
            let index = |key: &str| usize::try_from(from.get(key)?.as_u64()?).ok();
            let axis = index("axis").filter(|axis| *axis < 3)?;
            Some((axis, index("index")?))
        };
        plan.pinned = (list("pinned").iter())
            .filter_map(|from| {
                let (axis, index) = place(from)?;
                let at = from.get("at")?.as_f64()?;
                Some(PinnedPlane { axis, index, at })
            })
            .collect();
        plan.manual = (list("manual").iter())
            .filter_map(|from| {
                let (axis, index) = place(from)?;
                Some(ManualSite {
                    axis,
                    index,
                    plane_at: from.get("plane_at")?.as_f64()?,
                    at: point(from.get("at")?)?,
                    add: from.get("add")?.as_bool()?,
                })
            })
            .collect();
        self
    }

    /// As the panel holds it, without what is set in the view.
    fn json(&self) -> Value {
        let (plan, dowels, labels) = (&self.plan, &self.plan.dowels, &self.plan.labels);
        json!({
            "margin_xy": self.margin_xy,
            "margin_z": self.margin_z,
            "reach": self.reach,
            "axes": plan.axes,
            "layout": if plan.layout == Layout::Even { "even" } else { "full" },
            "least": plan.least_thickness,
            "adjust": plan.adjust,
            "adjust_limit": plan.adjust_limit,
            "discard": plan.discard_small,
            "small": plan.small_volume / 1000.0,
            "lay_flat": self.lay_flat,
            "loose_apart": self.loose_apart,
            "dowels": {
                "enabled": dowels.enabled,
                "type": if dowels.kind == DowelKind::Pin { "pin" } else { "dowel" },
                "shape": name_of(&SHAPES, &dowels.shape),
                "diameter": dowels.diameter,
                "length": dowels.length,
                "most": dowels.most,
                "wall": dowels.wall_margin,
                "spacing": dowels.spacing,
                "tolerance": dowels.tolerance,
                "scale_down": dowels.scale_down,
            },
            "labels": {
                "enabled": labels.enabled,
                "style": name_of(&STYLES, &labels.style),
                "height": labels.height,
                "depth": labels.depth,
            },
        })
    }

    /// What is kept from one run to the next (`save_settings`): the rest
    /// starts again at its default.
    fn kept(&self) -> BTreeMap<String, String> {
        let (plan, dowels) = (&self.plan, &self.plan.dowels);
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let layout = if plan.layout == Layout::Even {
            "even"
        } else {
            "full"
        };
        let kind = if dowels.kind == DowelKind::Pin {
            "pin"
        } else {
            "dowel"
        };
        [
            ("margin_xy", format!("{:.2}", self.margin_xy)),
            ("margin_z", format!("{:.2}", self.margin_z)),
            ("min_part_thickness", format!("{:.2}", plan.least_thickness)),
            ("layout", layout.into()),
            ("nozzle_reach", flag(self.reach)),
            ("dowels", flag(dowels.enabled)),
            ("dowel_type", kind.into()),
            ("dowel_shape", name_of(&SHAPES, &dowels.shape).into()),
            ("dowel_diameter", format!("{:.2}", dowels.diameter)),
            ("dowel_length", format!("{:.2}", dowels.length)),
            ("dowel_max_per_face", dowels.most.to_string()),
            ("dowel_wall_margin", format!("{:.2}", dowels.wall_margin)),
            ("dowel_min_spacing", format!("{:.2}", dowels.spacing)),
            ("dowel_tolerance", format!("{:.3}", dowels.tolerance)),
            ("dowel_scale_down", flag(dowels.scale_down)),
        ]
        .into_iter()
        .map(|(key, value)| (format!("split_fit_{key}"), value))
        .collect()
    }

    /// The defaults with what was kept over them (`load_settings`).
    fn of_kept(kept: &BTreeMap<String, String>) -> Self {
        let text = |key: &str| kept.get(&format!("split_fit_{key}"));
        let number = |key: &str| json!(text(key).and_then(|text| text.parse::<f64>().ok()));
        let flag = |key: &str| json!(text(key).map(|text| text == "1"));
        Self::default().with(&json!({
            "margin_xy": number("margin_xy"),
            "margin_z": number("margin_z"),
            "least": number("min_part_thickness"),
            "layout": text("layout"),
            "reach": flag("nozzle_reach"),
            "dowels": {
                "enabled": flag("dowels"),
                "type": text("dowel_type"),
                "shape": text("dowel_shape"),
                "diameter": number("dowel_diameter"),
                "length": number("dowel_length"),
                "most": text("dowel_max_per_face").and_then(|text| text.parse::<u64>().ok()),
                "wall": number("dowel_wall_margin"),
                "spacing": number("dowel_min_spacing"),
                "tolerance": number("dowel_tolerance"),
                "scale_down": flag("dowel_scale_down"),
            },
        }))
    }
}

fn point(value: &Value) -> Option<[f64; 3]> {
    let list = value.as_array().filter(|list| list.len() == 3)?;
    let mut out = [0.0; 3];
    for (held, x) in out.iter_mut().zip(list) {
        *held = x.as_f64()?;
    }
    Some(out)
}

/// A place to the hundredth of a millimetre, for drawing.
fn drawn(points: Vec<[f64; 3]>) -> Vec<f64> {
    let round = |x: f64| (x * 100.0).round() / 100.0;
    points.into_iter().flatten().map(round).collect()
}

fn box_json(bounds: &Box3) -> Value {
    json!([bounds.min, bounds.max])
}

fn one(x: f64) -> String {
    format!("{x:.1}")
}

fn signed(x: f64) -> String {
    format!("{x:+.1}")
}

fn cm3(volume: f64) -> String {
    format!("{:.2}", volume / 1000.0)
}

/// "152.0 x 80.0 x 40.0 mm".
fn size_text(size: [f64; 3]) -> String {
    format!("{:.1} x {:.1} x {:.1} mm", size[0], size[1], size[2])
}

/// Why a dowel added by hand was not placed (`refusal_text`).
fn refusal_text(why: ManualRefusal) -> String {
    match why {
        ManualRefusal::NotOnFace => tr("click on the material of a cut face"),
        ManualRefusal::NearEdge => tr("too close to the edge of the face"),
        ManualRefusal::NearOtherPlane => tr("too close to another cut"),
        ManualRefusal::NearDowel => tr("too close to another dowel (see Spacing)"),
        ManualRefusal::TooLittleMaterial => tr("too little material behind it"),
    }
}

/// What a warning says (`split_warning_text`).
fn warning_text(warning: &Warning, plan: &Plan) -> String {
    let plane = |index: usize| plan.planes.get(index).map_or(String::new(), |p| p.name());
    let piece = |index: Option<usize>| {
        let piece = index.and_then(|index| plan.pieces.get(index));
        piece
            .map(|piece| piece.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "1".into())
    };
    // The face by the two pieces it joins.
    let face = |index: usize| {
        plan.mates.get(index).map_or(String::new(), |mate| {
            let (below, above) = (piece(Some(mate.below)), piece(Some(mate.above)));
            format!("{} ({below} | {above})", mate.code)
        })
    };
    match *warning {
        Warning::NoUsableVolume => {
            tr("The margins leave no room on this printer. Make them smaller.")
        }
        Warning::TooManyParts { cells } => fill(
            &tr(
                "This would make %1% parts, more than the %2% Split to Fit makes. Check the margins, or scale the model down first.",
            ),
            &[&cells, &LARGEST_GRID],
        ),
        Warning::PartDoesNotFit { piece: at } => {
            let size = plan.pieces.get(at).map_or([0.0; 3], |p| p.bounds.size());
            fill(
                &tr("Part %1% (%2%) does not fit the printer."),
                &[&piece(Some(at)), &size_text(size)],
            )
        }
        Warning::BedNotRectangular => {
            tr("The bed is not rectangular: the parts are sized for a rectangle inside it.")
        }
        Warning::BedExclusion => {
            tr("The bed has excluded areas: the parts are sized for the rest of the bed.")
        }
        Warning::NozzleReach => tr("The parts are sized for the area both nozzles reach."),
        Warning::NotWatertight { edges } => fill(
            &tr(
                "The model has %1% open edges, so the parts may have holes. Repair the model first if you can.",
            ),
            &[&edges],
        ),
        Warning::Hollow { plane: at, wall } => fill(
            &tr(
                "The model looks hollow (walls about %1% mm at plane %2%): the cut faces are thin rings with little to glue.",
            ),
            &[&one(wall), &plane(at)],
        ),
        Warning::PlaneMoved { plane: at, by, why } => {
            let text = match why {
                Adjusted::ThinPieces => {
                    tr("Plane %1% moved %2% mm to avoid thin pieces on the cut face.")
                }
                Adjusted::DowelRoom => tr("Plane %1% moved %2% mm to leave more room for dowels."),
                Adjusted::FineDetail => tr("Plane %1% moved %2% mm to avoid fine detail."),
                Adjusted::RaggedOutline => tr("Plane %1% moved %2% mm to get a simpler cut face."),
                Adjusted::FlatFace => tr(
                    "Plane %1% moved %2% mm away from a flat face, so no paper-thin layer is left.",
                ),
                Adjusted::KeepFit => {
                    tr("Plane %1% moved %2% mm so the part next to it still fits the printer.")
                }
                Adjusted::Better => tr("Plane %1% moved %2% mm to a better place to cut."),
            };
            fill(&text, &[&plane(at), &signed(by)])
        }
        Warning::AdjustRefused { plane: at, by } => fill(
            &tr(
                "Plane %1% would cut better %2% mm away, but the part next to it would then not fit the printer.",
            ),
            &[&plane(at), &signed(by)],
        ),
        Warning::PlaneInDetail { plane: at, limit } => fill(
            &tr(
                "Plane %1% cuts through fine detail or thin pieces, and there is no better place within %2% mm. Drag it if that matters.",
            ),
            &[&plane(at), &format!("{limit:.0}")],
        ),
        Warning::AdjustImpossible { axis } => fill(
            &tr("The %1% planes were left as laid out: moving them would break the size rules."),
            &[&["X", "Y", "Z"][axis.min(2)]],
        ),
        Warning::SmallPart { piece: at, volume } => fill(
            &tr(
                "Part %1% is very small (%2% cm3). Drag a plane to make it bigger, or take care when gluing it.",
            ),
            &[&piece(at), &cm3(volume)],
        ),
        Warning::NoFlatFace { piece: at, area } => fill(
            &tr(
                "Part %1% has no flat face to stand on (%2% cm2 touches the bed): it needs supports, or turn it by hand.",
            ),
            &[&piece(at), &format!("{:.2}", area / 100.0)],
        ),
        Warning::DiscardedPieces { count, volume } => fill(
            &trn(
                "%1% small piece (%2% cm3 in all) is left out: \"Discard pieces smaller than\" is on.",
                "%1% small pieces (%2% cm3 in all) are left out: \"Discard pieces smaller than\" is on.",
                count as u64,
            ),
            &[&count, &cm3(volume)],
        ),
        Warning::NoDowel { mate, too_thin } => fill(
            &if too_thin {
                tr(
                    "Face %1% gets no dowel: there is too little solid material behind it. Glue that face.",
                )
            } else {
                tr("Face %1% gets no dowel: it is too small or too thin for one. Glue that face.")
            },
            &[&face(mate)],
        ),
        Warning::IslandsWithoutDowel { mate, count } => fill(
            &tr(
                "Face %1%: %2% of its separate pieces get no dowel (the limit per face was reached, or they are too small).",
            ),
            &[&face(mate), &count],
        ),
        Warning::DowelCanTurn { mate } => fill(
            &tr(
                "Face %1% has room for only one round dowel, so the parts can turn on it. Glue it, or use a square dowel.",
            ),
            &[&face(mate)],
        ),
        Warning::DowelScaledDown { mate, diameter } => fill(
            &tr("Face %1%: smaller dowels (%2% mm) to fit the face."),
            &[&face(mate), &one(diameter)],
        ),
        Warning::DowelShortened { mate, length } => fill(
            &tr("Face %1%: dowels shortened to %2% mm to stay inside the material."),
            &[&face(mate), &one(length)],
        ),
        Warning::ManualRefused { why, .. } => {
            fill(&tr("No dowel added there: %1%."), &[&refusal_text(why)])
        }
        Warning::LabelSmaller { mate, height } => fill(
            &tr("Face %1%: the label is smaller (%2% mm tall) to fit the face."),
            &[&face(mate), &one(height)],
        ),
        Warning::LabelPattern { mate } => fill(
            &tr("Face %1%: no room for the text, so it gets the dot pattern instead."),
            &[&face(mate)],
        ),
        Warning::NoLabel { mate } => fill(
            &tr(
                "Face %1% gets no label: there is no room clear of the edges and the dowels. Mark it by hand.",
            ),
            &[&face(mate)],
        ),
        Warning::LoosePieces { piece: at, count } => fill(
            &tr("Part %1% has %2% separate pieces. They are kept together in that part."),
            &[&piece(at), &count],
        ),
        Warning::OpenEdges { piece: at, count } => fill(
            &tr(
                "Part %1% has %2% open edges after the cut (the model was not watertight). Use Fix model on it.",
            ),
            &[&piece(at), &count],
        ),
    }
}

/// How bad it is (`split_warning_severity`).
fn level(warning: &Warning) -> &'static str {
    match warning {
        Warning::NoUsableVolume | Warning::TooManyParts { .. } | Warning::PartDoesNotFit { .. } => {
            "error"
        }
        Warning::BedNotRectangular
        | Warning::BedExclusion
        | Warning::NozzleReach
        | Warning::PlaneMoved { .. }
        | Warning::DowelShortened { .. }
        | Warning::DowelScaledDown { .. }
        | Warning::DiscardedPieces { .. }
        | Warning::LabelSmaller { .. }
        | Warning::LabelPattern { .. } => "note",
        _ => "warning",
    }
}

/// Where it is, to be shown on a click (`show_warning`).
fn place_of(warning: &Warning, plan: &Plan) -> Option<Box3> {
    let on_plane = |index: usize| {
        let plane = plan.planes.get(index)?;
        let mut bounds = plan.bounds;
        (bounds.min[plane.axis], bounds.max[plane.axis]) = (plane.at, plane.at);
        Some(bounds)
    };
    match *warning {
        Warning::PartDoesNotFit { piece } => plan.pieces.get(piece).map(|p| p.bounds),
        Warning::SmallPart { piece, .. }
        | Warning::NoFlatFace { piece, .. }
        | Warning::LoosePieces { piece, .. }
        | Warning::OpenEdges { piece, .. } => plan.pieces.get(piece?).map(|p| p.bounds),
        Warning::Hollow { plane, .. }
        | Warning::PlaneMoved { plane, .. }
        | Warning::AdjustRefused { plane, .. }
        | Warning::PlaneInDetail { plane, .. } => on_plane(plane),
        Warning::NoDowel { mate, .. }
        | Warning::IslandsWithoutDowel { mate, .. }
        | Warning::DowelCanTurn { mate }
        | Warning::DowelScaledDown { mate, .. }
        | Warning::DowelShortened { mate, .. }
        | Warning::LabelSmaller { mate, .. }
        | Warning::LabelPattern { mate }
        | Warning::NoLabel { mate } => {
            plan.mates.get(mate)?;
            let mut bounds = Box3::default();
            for p in plan.mate_lines(mate) {
                bounds.add(p);
            }
            (!bounds.is_empty()).then_some(bounds)
        }
        _ => None,
    }
}

fn plan_json(id: u64, plan: &Plan) -> Value {
    let usable = &plan.usable;
    let mut footprint = 0.0;
    let mut loose = 0usize;
    for piece in plan.kept() {
        let size = piece.bounds.size();
        footprint += size[0] * size[1];
        loose += usize::from(piece.index > 0);
    }
    let area = usable.size[0] * usable.size[1];
    let plates = if area > 0.0 {
        (footprint * ROOM / area).ceil().max(1.0)
    } else {
        1.0
    };
    let gone = plan.pieces.iter().filter(|piece| piece.discarded);
    let (left_out, left_volume) = gone.fold((0usize, 0.0), |(count, sum), piece| {
        (count + 1, sum + piece.volume)
    });
    let planes: Vec<Value> = (plan.planes.iter().enumerate())
        .map(|(at, plane)| {
            let mates =
                (0..plan.mates.len()).filter(|&mate| plan.faces[plan.mates[mate].face].plane == at);
            json!({
                "name": plane.name(),
                "axis": plane.axis,
                "index": plane.index,
                "at": plane.at,
                "nominal": plane.nominal,
                "pinned": plane.pinned,
                "cut": drawn(mates.flat_map(|mate| plan.mate_lines(mate)).collect()),
            })
        })
        .collect();
    let pieces: Vec<Value> = (plan.pieces.iter())
        .map(|piece| {
            let mates = piece.mates.iter().map(|&mate| &plan.mates[mate]);
            json!({
                "name": piece.name,
                "box": box_json(&piece.bounds),
                "size": size_text(piece.bounds.size()),
                "fits": piece.fits,
                "discarded": piece.discarded,
                "loose": piece.index > 0,
                "holes": mates.clone().map(|mate| mate.sites.len()).sum::<usize>(),
                "codes": mates.map(|mate| mate.code.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let sites: Vec<Value> = (plan.sites.iter())
        .map(|site| {
            json!({
                "name": site.name,
                "axis": plan.planes[site.plane].axis,
                "index": plan.planes[site.plane].index,
                "plane_at": plan.planes[site.plane].at,
                "at": site.at,
                "radius": 0.5 * site.diameter,
                "half": site.half_length,
                "manual": site.manual,
            })
        })
        .collect();
    let labels: Vec<[f64; 3]> = (plan.labels.iter())
        .flat_map(|label| split::label_lines(label).unwrap_or_default())
        .collect();
    let refused: Vec<usize> = (plan.warnings.iter())
        .filter_map(|warning| match warning {
            Warning::ManualRefused { site, .. } => Some(*site),
            _ => None,
        })
        .collect();
    let warnings: Vec<Value> = (plan.warnings.iter())
        .map(|warning| {
            json!({
                "level": level(warning),
                "text": warning_text(warning, plan),
                "refused": matches!(warning, Warning::ManualRefused { .. }),
                "box": place_of(warning, plan).as_ref().map(box_json),
            })
        })
        .collect();
    json!({
        "id": id,
        "valid": plan.valid,
        "usable": {
            "valid": usable.valid,
            "size": usable.size,
            "text": size_text(usable.size),
            "printer": size_text(usable.printer),
            "has_reach": usable.has_reach,
        },
        "bounds": box_json(&plan.bounds),
        "counts": plan.counts,
        "too_long": plan.too_long,
        "planes": planes,
        "pieces": pieces,
        "sites": sites,
        "labels": drawn(labels),
        "warnings": warnings,
        "refused": refused,
        "parts": plan.kept().count(),
        "misfits": plan.kept().filter(|piece| !piece.fits).count(),
        "plates": plates,
        "loose": loose,
        "left_out": left_out,
        "left_volume": cm3(left_volume),
    })
}

/// Plates as they are read: "1-3, 5" (`range`).
fn range(plates: &[u32]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while at < plates.len() {
        let mut end = at;
        while end + 1 < plates.len() && plates[end + 1] == plates[end] + 1 {
            end += 1;
        }
        out.push(if end > at {
            format!("{}-{}", plates[at], plates[end])
        } else {
            plates[at].to_string()
        });
        at = end + 1;
    }
    out.join(", ")
}

impl Session {
    pub(super) fn split_to_fit_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            // What the panel starts with, and what its "Reset" goes back to.
            "split_fit_options" => {
                let kept = lock(&self.state).store.data.split_to_fit.clone();
                Ok(json!({
                    "options": Choice::of_kept(&kept).json(),
                    "defaults": Choice::default().json(),
                }))
            }
            "split_fit_plan" => self.split_fit_plan(args),
            "split_fit_stop" => {
                let mut jobs = lock(&self.split_jobs);
                jobs.stop.store(true, Ordering::Relaxed);
                jobs.asked += 1;
                jobs.mesh = None;
                jobs.done = None;
                Ok(json!({}))
            }
            "split_fit_pick" => self.split_fit_pick(args),
            "split_fit_apply" => self.split_fit_apply(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The plan `id`, if it is still the last one made.
    fn split_fit_held(&self, args: &Value) -> Result<Arc<Held>, String> {
        let id = whole(args, "id")?;
        let jobs = lock(&self.split_jobs);
        (jobs.done.clone())
            .filter(|held| held.id == id)
            .ok_or_else(|| "that plan is no longer kept".into())
    }

    /// Plans the split of `copy` with `options` as the panel holds them,
    /// and what was set in the view (`pinned` planes, `manual` dowels). The
    /// options are kept for the next time.
    fn split_fit_plan(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.clone().ok_or("the project has no model")?;
        let copy = whole(args, "copy")?;
        let (id, stop, known) = {
            let mut jobs = lock(&self.split_jobs);
            jobs.stop.store(true, Ordering::Relaxed);
            jobs.stop = Arc::new(AtomicBool::new(false));
            jobs.asked += 1;
            jobs.done = None;
            let known = (jobs.mesh.as_ref())
                .filter(|(of, on, _)| Arc::ptr_eq(of, &file) && *on == copy)
                .map(|(_, _, mesh)| mesh.clone());
            (jobs.asked, jobs.stop.clone(), known)
        };
        let choice = {
            let kept = lock(&self.state).store.data.split_to_fit.clone();
            Choice::of_kept(&kept).with(args.get("options").unwrap_or(&Value::Null))
        };
        let of = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|one| one.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        if of.copies().len() > 1 {
            return Err(fill(
                &tr(
                    "This object has %1% copies. Split to Fit works on an object with one copy: delete the other copies first.",
                ),
                &[&of.copies().len()],
            ));
        }
        let settings = self.items_global(stage.id)?;
        let volume = printer_volume(&settings).map_err(|error| tr(&error.to_string()))?;
        let usable = split::usable(&volume, choice.margin_xy, choice.margin_z, choice.reach);
        let mesh = match known {
            Some(mesh) => mesh,
            None => Arc::new(
                (file.model.split_mesh(stage.bed().as_ref(), copy))
                    .map_err(|error| error.to_string())?,
            ),
        };
        let plan = split_plan(&mesh, &usable, &choice.plan, &|| {
            stop.load(Ordering::Relaxed)
        })
        .map_err(|error| match error {
            split::Error::Stopped => "stopped".to_owned(),
            other => other.to_string(),
        })?;
        let kept = choice.kept();
        lock(&self.state)
            .store
            .change(|data| data.split_to_fit = kept)?;
        let answer = plan_json(id, &plan);
        let mut jobs = lock(&self.split_jobs);
        if jobs.asked != id {
            return Err("stopped".into());
        }
        jobs.mesh = Some((file.clone(), copy, mesh));
        jobs.done = Some(Arc::new(Held {
            id,
            project: stage.id,
            file,
            copy,
            choice,
            plan,
        }));
        Ok(answer)
    }

    /// What a click on the plan points at, along `direction` from `origin`:
    /// a dowel (`site`), or a cut face's material (`axis`, `index`,
    /// `plane_at`, `at`); null for neither.
    fn split_fit_pick(&self, args: &Value) -> Result<Value, String> {
        let held = self.split_fit_held(args)?;
        let given = |key: &str| {
            args.get(key)
                .and_then(point)
                .ok_or_else(|| format!("{key} was not given"))
        };
        Ok(
            match split::pick(&held.plan, given("origin")?, given("direction")?) {
                Some(PickTarget::Site { site, .. }) => json!({ "site": site }),
                Some(PickTarget::Face { plane, at, .. }) => {
                    let plane = &held.plan.planes[plane];
                    json!({
                        "axis": plane.axis,
                        "index": plane.index,
                        "plane_at": plane.at,
                        "at": at,
                    })
                }
                None => Value::Null,
            },
        )
    }

    /// Carries out the plan `id`, as one step; `lay_flat` and `loose_apart`
    /// as the panel now has them, which need no plan of their own. Answers
    /// as `scene_edit`, with the parts' copies (`made`) and what is to be
    /// said of it (`note`).
    fn split_fit_apply(&self, args: &Value) -> Result<Value, String> {
        let held = self.split_fit_held(args)?;
        let stage = self.stage_of(args)?;
        let changed = "the project changed meanwhile; nothing was done";
        let file = &held.file;
        if held.project != stage.id
            || !(stage.file.as_ref()).is_some_and(|now| Arc::ptr_eq(now, file))
        {
            return Err(changed.into());
        }
        let choice = held.choice.clone().with(&json!({
            "lay_flat": args.get("lay_flat"),
            "loose_apart": args.get("loose_apart"),
        }));
        let (arrange, settings) = self.arrange_choice(stage.id)?;
        let bed = stage.bed();
        let name = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|one| one.id() == held.copy))
            .map(|object| object.name().to_owned())
            .unwrap_or_default();
        let (id, cancel, progress) = self.mesh_start();
        let watch = SplitWatch {
            progress: &|done, all| {
                progress.store((done * 100 / all.max(1)) as i32, Ordering::Relaxed);
            },
            stopped: &|| cancel.load(Ordering::Relaxed),
        };
        let mut model = file.model.clone();
        let done = model.split_to_fit(
            bed.as_ref(),
            held.copy,
            &held.plan,
            &choice.plan,
            choice.lay_flat,
            &watch,
        );
        // Arranging is part of it: called off then, nothing is done either.
        let arranged = match (&bed, &done) {
            (Some(bed), Ok(Some(done))) if !cancel.load(Ordering::Relaxed) => {
                Some(model.arrange_split(bed, Some(&settings), &arrange, done, choice.loose_apart))
            }
            _ => None,
        };
        self.mesh_ended(id, &cancel)?;
        let done = done
            .map_err(|error| {
                fill(
                    &tr("Split to Fit could not split \"%1%\": %2%"),
                    &[&name, &tr(&error.to_string())],
                )
            })?
            .ok_or("stopped")?;
        let pins = choice.plan.dowels.kind == DowelKind::Pin;
        let mut note = fill(
            &tr("\"%1%\" was split into %2% parts."),
            &[&name, &done.parts.len()],
        );
        let mut say = |text: String| {
            note.push(' ');
            note.push_str(&text);
        };
        if !done.dowels.is_empty() {
            let text = if pins {
                tr("%1% pins to print were added.")
            } else {
                tr("%1% dowels to print were added.")
            };
            say(fill(&text, &[&done.dowels.len()]));
        }
        let laid = done.parts.iter().filter(|part| part.laid).count();
        if laid > 0 {
            say(fill(
                &tr("%1% parts were turned to lie on a cut face."),
                &[&laid],
            ));
        }
        if done.labels_on_bed > 0 {
            say(fill(
                &tr(
                    "%1% labels are on a face that now lies on the bed: they print as a dent in the bottom.",
                ),
                &[&done.labels_on_bed],
            ));
        }
        if done.labels > 0 {
            say(fill(
                &tr("%1% matching labels were recessed into the cut faces."),
                &[&done.labels],
            ));
        }
        for warning in &done.warnings {
            note.push('\n');
            note.push_str(&warning_text(warning, &held.plan));
        }
        if let Some(arranged) = arranged {
            let arranged = arranged.map_err(|error| error.to_string())?;
            let names = [
                tr("parts"),
                tr("loose parts"),
                if pins { tr("pins") } else { tr("dowels") },
            ];
            let groups: Vec<String> = (0..3)
                .filter(|&group| !arranged.plates[group].is_empty())
                .map(|group| {
                    let plates = &arranged.plates[group];
                    let on = if plates.len() == 1 {
                        tr("plate %1%")
                    } else {
                        tr("plates %1%")
                    };
                    let mut text = format!("{}: {}", names[group], fill(&on, &[&range(plates)]));
                    if arranged.shares[group] {
                        text.push(' ');
                        text.push_str(&tr("(shared with the groups before)"));
                    }
                    text
                })
                .collect();
            if !groups.is_empty() {
                let arranged = tr("Split to Fit arranged the result.");
                note.push_str(&format!("\n{arranged} {}.", groups.join("; ")));
            }
            if !arranged.unplaced.is_empty() {
                note.push('\n');
                note.push_str(&fill(
                    &tr(
                        "Not on any plate (left beside the plates): %1%. Place them by hand or arrange again.",
                    ),
                    &[&arranged.unplaced.join(", ")],
                ));
            }
        }
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(stage.id)
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            let project = &mut state.projects[at];
            if !(project.file.as_ref()).is_some_and(|now| Arc::ptr_eq(now, file)) {
                return Err(changed.into());
            }
            let before = project.file.replace(Arc::new(File::of(model)));
            push_step(project, STEP, before, None);
        }
        {
            let mut jobs = lock(&self.split_jobs);
            jobs.mesh = None;
            jobs.done = None;
        }
        let made: Vec<u64> = done.parts.iter().map(|part| part.copy).collect();
        self.edited(
            stage.id,
            json!({ "done": STEP, "made": made, "note": note }),
        )
    }
}

#[cfg(test)]
mod tests;
