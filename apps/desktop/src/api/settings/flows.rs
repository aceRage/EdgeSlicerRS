//! A process's values for each nozzle flow (Standard, High Flow), and for
//! each nozzle where the project has them apart: which place of a list the
//! pages show and set. The reference's selector over the "Speed" page
//! (Tab.cpp `register_flow_variant_view`, `refresh_flow_variant_view`,
//! `nozzle_slot_index`, `maybe_dual_write_flow_variant`,
//! `on_copy_standard_to_high_flow`; FlowVariantEdit.cpp).
//!
//! What a list's place means is the reference's, and what the engine reads
//! (`edge_config::variants::process_entry`):
//! - the place of a flow is its place in `process_flow_support` (the U1's
//!   "standard", "high_flow"). Bambu's processes do not carry that list;
//!   it is worked out from the names of their places
//!   (BambuFlowSupport.cpp `derive`): "Direct Drive Standard" then
//!   "Direct Drive High Flow" are the two flows. The places after them
//!   (E3D High Flow, TPU, the H2's second extruder) are not read;
//! - with `process_extruder_values` on, each nozzle reads its own places,
//!   those of `print_extruder_id` with the flow `print_extruder_variant`
//!   names;
//! - with a size at each place (`print_extruder_nozzle_diameter`), a nozzle
//!   reads those of its size and flow, whichever it is ("Edit by nozzle
//!   size", Tab.cpp `on_split_by_nozzle_size`).
//!
//! What is set by hand is named by what it is for, not by its place
//! (`outer_wall_speed#high_flow`, `#standard@2` of nozzle 2, `#standard@0.6mm` of 0.6 mm nozzles), so that it
//! goes with the project to a process with its places in another order, as
//! the reference matches them by name (PresetBundle.cpp
//! `print_carry_variant_labels`). A process that has no such place leaves
//! it out.
//!
//! **Differs**: the four settings the slicer reads once for the print
//! ([`PRINT_WIDE_PROCESS_KEYS`]) have one value here, whichever flow is
//! shown. The reference shows a High flow value of them that nothing reads.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::{
    Settings, Value as Setting,
    variants::{PER_NOZZLE_PROCESS_KEYS, process_entry, process_extruder},
};
use serde_json::{Value, json};

use super::Described;

/// "Edit nozzles separately" and "Link nozzles" (Tab.cpp
/// `on_apply_nozzle_to_all`) are kept with what is set by hand under the
/// setting that says the slicer reads each nozzle's places: "1" over a
/// process with one set of values, "0" over one that has them apart. The
/// process under the pages is then the one so laid out ([`switched`]), and
/// each value goes by its name as ever.
pub(in crate::api) const SEPARATE: &str = "process_extruder_values";

/// The settings that lay out a process's places, one of the person's own
/// presets' as well as [`SEPARATE`].
pub(in crate::api) const PLACES: [&str; 3] = [
    "print_extruder_id",
    "print_extruder_variant",
    "print_extruder_nozzle_diameter",
];

/// "Edit by nozzle size" and "Link nozzle sizes" (Tab.cpp
/// `on_split_by_nozzle_size`) the same way, under the setting that says the
/// size each place is for: the sizes over a process with one set of values,
/// "0" over one that has them by size.
pub(in crate::api) const SIZES: &str = "print_extruder_nozzle_diameter";

/// Whether a name of what is set by hand is one of the two switches.
pub(in crate::api) fn is_switch(name: &str) -> bool {
    name == SEPARATE || name == SIZES
}

/// The sizes a process has values for, as [`SIZES`] is kept.
pub(super) fn sizes_text(sizes: &[f64]) -> String {
    let each: Vec<String> = sizes.iter().map(f64::to_string).collect();
    each.join(",")
}

/// The switches that give another process the places `process` has: each
/// nozzle's, or each size's.
pub(in crate::api) fn switches_of(process: &Settings) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if edge_engine::nozzles_split(process) {
        out.push((SEPARATE.to_owned(), "1".to_owned()));
    }
    if let Some(mut sizes) = edge_config::variants::place_sizes(process) {
        sizes.retain(|size| *size > 0.0);
        sizes.sort_by(f64::total_cmp);
        sizes.dedup();
        out.push((SIZES.to_owned(), sizes_text(&sizes)));
    }
    out
}

/// The process as the switches in `own` have it; none where that changes
/// nothing (another printer has one nozzle, another preset is split).
pub(in crate::api) fn switched(
    process: &Settings,
    own: &BTreeMap<String, String>,
    nozzles: usize,
) -> Option<Settings> {
    let switch = |key: &str| own.get(key).map(String::as_str);
    let (separate, sizes) = (switch(SEPARATE), switch(SIZES));
    let mut now: Option<Settings> = None;
    let mut lay = |next: &dyn Fn(&Settings) -> Option<Settings>| {
        if let Some(next) = next(now.as_ref().unwrap_or(process)) {
            now = Some(next);
        }
    };
    // Linked first: a process is split one way or the other.
    if separate.is_some_and(|switch| switch != "1") {
        lay(&edge_engine::link_nozzles);
    }
    if sizes == Some("0") {
        lay(&edge_engine::link_sizes);
    }
    if separate == Some("1") {
        lay(&|process| edge_engine::split_nozzles(process, nozzles));
    }
    if let Some(sizes) = sizes.filter(|sizes| *sizes != "0") {
        let sizes: Vec<f64> = (sizes.split(','))
            .filter_map(|size| size.trim().parse().ok())
            .collect();
        lay(&|process| edge_engine::split_sizes(process, &sizes));
    }
    now
}

/// Every value of the settings a nozzle may have its own of, for the
/// process laid out as `next`: all go on with those of the nozzle or size
/// `from`.
pub(super) fn relaid(
    now: (&Layout, &Settings),
    next: (&Layout, &Settings),
    from: Whose,
) -> Vec<(&'static str, Place, String)> {
    let mut out = Vec::new();
    for key in PER_NOZZLE_PROCESS_KEYS {
        let value = value_in(now.1, key);
        for place in next.0.places(value_in(next.1, key)) {
            let source = |nozzle, flow| now.0.get(value, Place { nozzle, flow });
            let text = (source(from, place.flow))
                .or_else(|| source(from, Flow::Standard))
                .or_else(|| source(now.0.first(), place.flow));
            if let Some(text) = text {
                out.push((key, place, text));
            }
        }
    }
    out
}

const STANDARD: &str = "standard";
const HIGH_FLOW: &str = "high_flow";

/// A nozzle flow a process has values for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::api) enum Flow {
    Standard,
    High,
}

impl Flow {
    const ALL: [Flow; 2] = [Flow::Standard, Flow::High];

    pub(super) fn name(self) -> &'static str {
        match self {
            Flow::Standard => STANDARD,
            Flow::High => HIGH_FLOW,
        }
    }

    pub(super) fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|flow| flow.name() == name)
    }

    /// The word for it after a setting's label.
    pub(in crate::api) fn label(self) -> &'static str {
        match self {
            Flow::Standard => "Standard flow",
            Flow::High => "High flow",
        }
    }
}

/// Whose values: those of the nozzle of a number (from 0), or of every
/// nozzle of a size (in thousandths of a millimetre) where the process has
/// them by size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::api) enum Whose {
    Nozzle(usize),
    Size(u32),
}

impl Default for Whose {
    fn default() -> Self {
        Whose::Nozzle(0)
    }
}

impl Whose {
    fn of_size(size: f64) -> Self {
        Whose::Size((size * 1000.0).round() as u32)
    }

    /// The size in mm, as the reference words it.
    pub(in crate::api) fn size(self) -> Option<String> {
        match self {
            Whose::Nozzle(_) => None,
            Whose::Size(size) => Some((f64::from(size) / 1000.0).to_string()),
        }
    }

    /// The nozzle's number, from 1.
    pub(in crate::api) fn number(self) -> Option<usize> {
        match self {
            Whose::Nozzle(nozzle) => Some(nozzle + 1),
            Whose::Size(_) => None,
        }
    }
}

/// What the pages show and set: the values of one flow or of both, of one
/// nozzle or size (by its number among those there are, from 0) where they
/// have their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(in crate::api) struct View {
    nozzle: Whose,
    shown: Shown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Shown {
    #[default]
    Standard,
    High,
    Both,
}

impl View {
    /// `flow` ("standard", the default; "high_flow"; "both") and `nozzle`
    /// (from 1) of a call.
    pub(super) fn of(args: &Value) -> Result<Self, String> {
        let shown = match args.get("flow").and_then(Value::as_str) {
            None | Some(STANDARD) => Shown::Standard,
            Some(HIGH_FLOW) => Shown::High,
            Some("both") => Shown::Both,
            Some(other) => return Err(format!("there is no nozzle flow named {other}")),
        };
        let nozzle = match args.get("nozzle").and_then(Value::as_u64) {
            None => 0,
            Some(number) => (usize::try_from(number).ok())
                .and_then(|number| number.checked_sub(1))
                .ok_or("nozzles count from 1")?,
        };
        Ok(Self {
            nozzle: Whose::Nozzle(nozzle),
            shown,
        })
    }

    /// The one value a name of what is set by hand is of.
    pub(super) fn at(place: Place) -> Self {
        Self {
            nozzle: place.nozzle,
            shown: match place.flow {
                Flow::Standard => Shown::Standard,
                Flow::High => Shown::High,
            },
        }
    }

    fn flows(self) -> &'static [Flow] {
        match self.shown {
            Shown::Standard => &[Flow::Standard],
            Shown::High => &[Flow::High],
            Shown::Both => &Flow::ALL,
        }
    }
}

/// Which of a setting's values: that of a flow, on a nozzle or a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::api) struct Place {
    pub(in crate::api) nozzle: Whose,
    pub(in crate::api) flow: Flow,
}

impl Place {
    pub(super) fn name(self, key: &str) -> String {
        let flow = self.flow.name();
        match (self.nozzle, self.nozzle.size()) {
            (_, Some(size)) => format!("{key}#{flow}@{size}mm"),
            (Whose::Nozzle(nozzle), _) if nozzle > 0 => format!("{key}#{flow}@{}", nozzle + 1),
            _ => format!("{key}#{flow}"),
        }
    }
}

/// The setting a name of what is set by hand is of, and which value of it.
pub(in crate::api) fn split(name: &str) -> (&str, Option<Place>) {
    let place = |rest: &str| {
        let (flow, nozzle) = match rest.split_once('@') {
            Some((flow, whose)) => {
                let whose = match whose.strip_suffix("mm") {
                    Some(size) => Whose::of_size(size.parse().ok()?),
                    None => Whose::Nozzle(whose.parse::<usize>().ok()?.checked_sub(1)?),
                };
                (flow, whose)
            }
            None => (rest, Whose::default()),
        };
        Some(Place {
            nozzle,
            flow: Flow::of(flow)?,
        })
    };
    match name.split_once('#') {
        Some((key, rest)) => (key, place(rest)),
        None => (name, None),
    }
}

/// How a process lays out its values for each flow and nozzle or size.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::api) struct Layout {
    /// The flows by column.
    columns: Vec<Option<Flow>>,
    /// The nozzle or size and the flow of each place, where they have values
    /// of their own; empty where they have not.
    slots: Vec<(Whose, Option<Flow>)>,
}

/// The flow a process's name for a place is of (PrintConfig.cpp
/// `process_variant_flow_mode`).
fn flow_of_variant(variant: &str) -> Option<Flow> {
    let nozzle = ["Direct Drive ", "Bowden "]
        .iter()
        .find_map(|drive| variant.trim().strip_prefix(drive))?;
    match nozzle {
        "Standard" => Some(Flow::Standard),
        "High Flow" => Some(Flow::High),
        _ => None,
    }
}

impl Layout {
    pub(in crate::api) fn of(process: &Settings) -> Self {
        let texts = |key: &str| process.texts(key).unwrap_or_default();
        let variants = texts("print_extruder_variant");
        let mut columns: Vec<Option<Flow>> = (texts("process_flow_support").iter())
            .filter(|name| !name.trim().is_empty())
            .map(|name| Flow::of(name.trim()))
            .collect();
        // Not said, or still the default: by the places' names.
        if columns.is_empty() || columns == [Some(Flow::Standard)] {
            let drive = |at: usize, flow: &str| {
                let name = variants.get(at)?.trim().strip_suffix(flow)?;
                ["Direct Drive", "Bowden"].contains(&name).then_some(name)
            };
            let standard = drive(0, " Standard");
            columns = vec![Some(Flow::Standard)];
            if standard.is_some() && standard == drive(1, " High Flow") {
                columns.push(Some(Flow::High));
            }
        }
        let mut slots = Vec::new();
        if process.flag("process_extruder_values").ok().flatten() == Some(true) {
            let ids = texts("print_extruder_id");
            let mut nozzles = 0;
            // PrintConfig.cpp `process_extruder_variant_slots`: 1, 1, .., 2, .., n.
            let read = (ids.len() == variants.len()).then(|| {
                (ids.iter().zip(variants))
                    .map(|(id, variant)| {
                        let id: usize = id.trim().parse().ok()?;
                        if id == nozzles + 1 {
                            nozzles += 1;
                        } else if nozzles == 0 || id != nozzles {
                            return None;
                        }
                        Some((Whose::Nozzle(id - 1), flow_of_variant(variant)))
                    })
                    .collect::<Option<Vec<_>>>()
            });
            if nozzles > 1 {
                slots = read.flatten().unwrap_or_default();
            }
        } else if let Some(sizes) = edge_config::variants::place_sizes(process) {
            // NozzleProcess.cpp `process_diameter_slot`: of any tool.
            let any = |id: &String| id.trim() == "0";
            let ids = texts("print_extruder_id");
            slots = (sizes.iter().zip(ids).zip(variants))
                .map(|((size, id), variant)| {
                    let flow = flow_of_variant(variant).filter(|_| *size > 0.0 && any(id));
                    (Whose::of_size(*size), flow)
                })
                .collect();
        }
        Self { columns, slots }
    }

    /// The nozzles or sizes with values of their own; none where they share.
    pub(super) fn whose(&self) -> Vec<Whose> {
        let mut whose: Vec<Whose> = Vec::new();
        for (each, flow) in &self.slots {
            if flow.is_some() && !whose.contains(each) {
                whose.push(*each);
            }
        }
        whose
    }

    /// How many there are of them.
    fn nozzles(&self) -> usize {
        self.whose().len()
    }

    /// Whose the values are that all share where a list has no others.
    pub(super) fn first(&self) -> Whose {
        self.whose().first().copied().unwrap_or_default()
    }

    /// The sizes with values of their own, as the reference words them.
    pub(super) fn sizes(&self) -> Vec<String> {
        self.whose().into_iter().filter_map(Whose::size).collect()
    }

    fn by_size(&self) -> bool {
        matches!(self.first(), Whose::Size(_))
    }

    /// Whose values a view is of: the pages ask by number.
    pub(super) fn shown(&self, view: View) -> Whose {
        let whose = self.whose();
        match view.nozzle {
            own if whose.contains(&own) => own,
            Whose::Nozzle(at) if self.by_size() => whose.get(at).copied().unwrap_or(whose[0]),
            _ => self.first(),
        }
    }

    /// The number, from 0, of what a view shows.
    pub(super) fn number(&self, view: View) -> usize {
        let shown = self.shown(view);
        (self.whose().iter())
            .position(|own| *own == shown)
            .unwrap_or(0)
    }

    fn has(&self, flow: Flow) -> bool {
        self.columns.contains(&Some(flow))
    }

    /// Whether there is more than one value to tell apart.
    pub(in crate::api) fn apart(&self) -> bool {
        self.columns.len() > 1 || self.nozzles() > 1
    }

    /// Whether a setting has its values told apart here.
    pub(in crate::api) fn holds(&self, key: &str) -> bool {
        self.apart() && PER_NOZZLE_PROCESS_KEYS.contains(&key)
    }

    /// Where a list of `size` values has the one of `place`, if the
    /// process has one: Tab.cpp `nozzle_slot_index`, else the flow's
    /// column. May be past the end of a list that is shorter than the
    /// flows; see [`Layout::filled`].
    fn at(&self, size: usize, place: Place) -> Option<usize> {
        if !self.has(place.flow) {
            return None;
        }
        if !self.slots.is_empty() && size == self.slots.len() {
            return (self.slots.iter()).position(|slot| *slot == (place.nozzle, Some(place.flow)));
        }
        let column = || {
            self.columns
                .iter()
                .position(|flow| *flow == Some(place.flow))
        };
        (place.nozzle == self.first()).then(column).flatten()
    }

    /// A list with a value for each flow (Preset.cpp `normalize`): one
    /// that is shorter has its first for the rest.
    fn filled(&self, value: Option<&Setting>) -> Vec<String> {
        let mut items = match value {
            Some(Setting::Many(items)) => items.clone(),
            Some(Setting::One(text)) => vec![text.clone()],
            None => Vec::new(),
        };
        if items.len() < self.columns.len() {
            let first = items.first().cloned().unwrap_or_default();
            items.resize(self.columns.len(), first);
        }
        items
    }

    /// Every value a setting has here, by place.
    pub(in crate::api) fn places(&self, value: Option<&Setting>) -> Vec<Place> {
        let size = self.filled(value).len();
        let mut whose = self.whose();
        if whose.is_empty() {
            whose.push(Whose::default());
        }
        (whose.into_iter())
            .flat_map(|nozzle| Flow::ALL.map(|flow| Place { nozzle, flow }))
            .filter(|place| self.at(size, *place).is_some())
            .collect()
    }

    /// The values the pages show of a setting, the one in the field
    /// first. A nozzle with no value of that flow shows its Standard one;
    /// a list without a value for each nozzle, the one they share.
    pub(super) fn seen(&self, value: Option<&Setting>, view: View) -> Vec<Place> {
        let places = self.places(value);
        let wanted = self.shown(view);
        let nozzle = if places.iter().any(|place| place.nozzle == wanted) {
            wanted
        } else {
            self.first()
        };
        let own: Vec<Place> = (places.iter())
            .filter(|place| place.nozzle == nozzle)
            .copied()
            .collect();
        let shown: Vec<Place> = (own.iter())
            .filter(|place| view.flows().contains(&place.flow))
            .copied()
            .collect();
        if shown.is_empty() {
            own.into_iter().take(1).collect()
        } else {
            shown
        }
    }

    /// The value of one place.
    pub(in crate::api) fn get(&self, value: Option<&Setting>, place: Place) -> Option<String> {
        let items = self.filled(value);
        items.get(self.at(items.len(), place)?).cloned()
    }

    /// The setting with `text` in one place; none where there is no such
    /// place.
    pub(in crate::api) fn with(
        &self,
        value: Option<&Setting>,
        place: Place,
        text: String,
    ) -> Option<Setting> {
        let mut items = self.filled(value);
        let at = self.at(items.len(), place)?;
        *items.get_mut(at)? = text;
        Some(Setting::Many(items))
    }

    /// The settings as the rules and the questions are to see them: of
    /// each list with values apart, the one the pages show
    /// (ConfigManipulation.cpp `toggle_print_fff_options`,
    /// `flow_variant_index`).
    pub(super) fn as_seen(&self, settings: &Settings, view: View) -> Settings {
        let mut out = settings.clone();
        if !self.apart() {
            return out;
        }
        for key in PER_NOZZLE_PROCESS_KEYS {
            let value = settings.get(key);
            let place = self.seen(value, view).first().copied();
            if let Some(text) = place.and_then(|place| self.get(value, place)) {
                out.insert(key, Setting::One(text));
            }
        }
        out
    }

    /// Whether what is set by hand under this name has a place here: any
    /// setting that is not told apart, and a value this process has.
    pub(in crate::api) fn takes(&self, name: &str, process: &Settings) -> bool {
        match split(name) {
            (key, Some(place)) => {
                self.holds(key) && self.places(value_in(process, key)).contains(&place)
            }
            (_, None) => !name.contains('#'),
        }
    }

    /// What is set by hand with a setting set for all its values at once
    /// (a calibration's) named for each of them.
    pub(super) fn spread(
        &self,
        over: &BTreeMap<String, String>,
        process: &Settings,
    ) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (name, value) in over {
            if !name.contains('#') && self.holds(name) {
                for place in self.places(value_in(process, name)) {
                    out.insert(place.name(name), value.clone());
                }
            }
        }
        for (name, value) in over {
            if name.contains('#') || !self.holds(name) {
                out.insert(name.clone(), value.clone());
            }
        }
        out
    }

    /// The selector over the page: the flows and the nozzles to pick
    /// from, what is shown, which filaments read each, and where values
    /// are `changed` (by what is set by hand or on an item). Null where
    /// the process has one value of each setting.
    pub(super) fn json(
        &self,
        settled: &Settings,
        view: View,
        filaments: usize,
        changed: &BTreeSet<Place>,
    ) -> Value {
        if !self.apart() {
            return Value::Null;
        }
        let probe = value_in(settled, "outer_wall_speed");
        let size = self.filled(probe).len();
        let nozzle = (self.seen(probe, view).first()).map_or(self.first(), |place| place.nozzle);
        // Which filaments a nozzle of its own process prints is known
        // where they are on it by hand, or each is on its own tool.
        // So is a filament's flow, where the nozzles differ in it.
        let by_hand = matches!(
            settled.text("filament_map_mode"),
            Some("Manual" | "Nozzle Manual")
        );
        let tools = settled.texts("nozzle_diameter").map_or(1, <[String]>::len);
        let several = match self.by_size() {
            true => tools > 2,
            false => self.nozzles() > 2,
        };
        let known = by_hand || !shared_out(settled) && (self.slots.is_empty() || several);
        // A nozzle given a size in the project takes the process of its size
        // (edge-engine `nozzle_process`), not these values.
        let elsewhere = |filament: usize| {
            let sizes = settled.texts("nozzle_diameter").map_or(1, <[String]>::len);
            let tool = process_extruder(settled, sizes, filament);
            (settled
                .texts("nozzle_diameter_override")
                .unwrap_or_default())
            .get(tool)
            .and_then(|size| size.trim().parse::<f64>().ok())
            .is_some_and(|size| size > 0.0)
        };
        let readers = |place: Place| -> Vec<usize> {
            (0..filaments)
                .filter(|filament| {
                    known
                        && !elsewhere(*filament)
                        && self.at(size, place) == Some(process_entry(settled, size, *filament))
                })
                .map(|filament| filament + 1)
                .collect()
        };
        let flows: Vec<Value> = (Flow::ALL.into_iter())
            .filter(|flow| self.has(*flow))
            .map(|flow| {
                let place = Place { nozzle, flow };
                json!({
                    "flow": flow.name(),
                    "filaments": readers(place),
                    "changed": changed.contains(&place),
                })
            })
            .collect();
        let whose = self.whose();
        let nozzles: Vec<Value> = (whose.iter())
            .map(|own| {
                json!({
                    "label": match *own {
                        Whose::Nozzle(nozzle) => nozzle_label(settled, nozzle, whose.len()),
                        Whose::Size(_) => format!("{} mm", own.size().unwrap_or_default()),
                    },
                    "changed": changed.iter().any(|place| place.nozzle == *own),
                })
            })
            .collect();
        json!({
            "flows": flows,
            "nozzles": nozzles,
            "by_size": self.by_size(),
            "flow": match view.shown {
                Shown::High if self.has(Flow::High) => HIGH_FLOW,
                Shown::Both if self.has(Flow::High) => "both",
                _ => STANDARD,
            },
            "nozzle": whose.iter().position(|own| *own == nozzle).unwrap_or(0) + 1,
            // Else the slice decides which filament reads which.
            "known": known,
            "differ": self.differ(settled, nozzle),
        })
    }

    /// Whether a nozzle's two flows have a value that is not the same.
    fn differ(&self, settled: &Settings, nozzle: Whose) -> bool {
        PER_NOZZLE_PROCESS_KEYS.iter().any(|key| {
            let value = settled.get(key);
            let of = |flow| self.get(value, Place { nozzle, flow });
            of(Flow::High).is_some_and(|high| Some(high) != of(Flow::Standard))
        })
    }

    /// The view to answer for: both flows are shown as one only while
    /// their values are alike, else a speed would be shown that one of
    /// them does not print with. A value given back to the preset, an undo
    /// or another preset can set them apart; Standard is shown then. The
    /// reference keeps them alike by writing Standard's saved value into
    /// High flow when one is given back (Tab.cpp
    /// `maybe_dual_write_flow_variant`), which leaves High flow changed.
    pub(super) fn honest(&self, settled: &Settings, view: View) -> View {
        let nozzle = (self
            .seen(value_in(settled, "outer_wall_speed"), view)
            .first())
        .map_or(self.first(), |place| place.nozzle);
        if view.shown == Shown::Both && self.differ(settled, nozzle) {
            return View {
                shown: Shown::Standard,
                ..view
            };
        }
        view
    }
}

/// Whether a printer shares the filaments out while slicing over nozzles of
/// different flow, where no map is set by hand (Bambu's with two nozzles, or
/// with a rack that holds both).
fn shared_out(settled: &Settings) -> bool {
    edge_engine::flows_shared_out(settled)
}

/// A setting's value, else the reference's default.
pub(super) fn value_in<'a>(settings: &'a Settings, key: &str) -> Option<&'a Setting> {
    settings
        .get(key)
        .or_else(|| edge_config::reference_defaults().get(key))
}

/// Which side a nozzle is on, on a Bambu printer with two.
pub(super) fn nozzle_side(settled: &Settings, nozzle: usize, count: usize) -> Option<String> {
    let sided = count == 2
        && (settled.texts("extruder_variant_list")).is_some_and(|lists| {
            let names: BTreeSet<&str> = (lists.iter())
                .flat_map(|list| list.split(','))
                .filter(|name| !name.is_empty())
                .collect();
            names.len() > 1
        });
    sided.then(|| match nozzle {
        0 => super::tr("Left"),
        _ => super::tr("Right"),
    })
}

/// The size of a nozzle (from 0) as the project has it, in the words of
/// [`Whose::size`].
pub(super) fn nozzle_size(settled: &Settings, nozzle: usize) -> Option<String> {
    let of = |key: &str| -> Option<f64> {
        let size: f64 = settled.texts(key)?.get(nozzle)?.trim().parse().ok()?;
        (size > 0.0).then_some(size)
    };
    let size = of("nozzle_diameter_override").or_else(|| of("nozzle_diameter"))?;
    Whose::of_size(size).size()
}

/// What a nozzle is called on the selector (Tab.cpp
/// `nozzle_switch_labels`): its side on a Bambu printer with two, else
/// T1, T2, ..; with its size where they differ.
pub(super) fn nozzle_label(settled: &Settings, nozzle: usize, count: usize) -> String {
    let name = nozzle_side(settled, nozzle, count).unwrap_or_else(|| format!("T{}", nozzle + 1));
    let sizes: Vec<f64> = (settled.texts("nozzle_diameter").unwrap_or_default().iter())
        .filter_map(|size| size.trim().parse().ok())
        .collect();
    match sizes.get(nozzle) {
        Some(size) if sizes.iter().any(|other| (other - size).abs() > 1e-6) => {
            format!("{name} {size}")
        }
        _ => name,
    }
}

/// Values copied from one flow to the other, of one nozzle
/// (FlowVariantEdit.cpp `copy_flow_variant_slot`): each setting's new
/// value by the name it is set under.
pub(super) fn copied(
    layout: &Layout,
    settled: &Settings,
    view: View,
    from: Flow,
) -> Vec<(&'static str, Place, String)> {
    let to = match from {
        Flow::Standard => Flow::High,
        Flow::High => Flow::Standard,
    };
    (PER_NOZZLE_PROCESS_KEYS.iter())
        .filter_map(|key| {
            let value = value_in(settled, key);
            let nozzle = layout.seen(value, view).first()?.nozzle;
            let source = layout.get(value, Place { nozzle, flow: from })?;
            let place = Place { nozzle, flow: to };
            layout.get(value, place)?;
            Some((*key, place, source))
        })
        .collect()
}

/// The flow a copy takes its values from: `copy` of a call.
pub(super) fn copy_from(args: &Value) -> Result<Option<Flow>, String> {
    match args.get("copy").and_then(Value::as_str) {
        None => Ok(None),
        Some(name) => Flow::of(name)
            .map(Some)
            .ok_or_else(|| format!("there is no nozzle flow named {name}")),
    }
}

/// One place's text as the pages show it.
pub(super) fn shown_place(
    layout: &Layout,
    option: &Described,
    value: Option<&Setting>,
    place: Place,
) -> Option<String> {
    Some(super::shown_text(option, &layout.get(value, place)?))
}

#[cfg(test)]
mod tests;
