//! A traced picture as parts that can be changed again ("Trace to shapes",
//! ImageTrace.cpp): each colour level a small SVG drawing of its own, with
//! the settings of the trace, the level's place in the picture and, in the
//! first one, a small copy of the picture in its metadata. That is all a
//! project keeps of it, so it goes both ways with the C++ slicer.
//!
//! The drawing in a project can be anyone's: numbers out of range are
//! brought into it, and one that makes no sense is no trace.

pub use edge_svg::dxf;

use edge_geom::{Coord, ExPolygon, Point2, UNITS_PER_MM};
use serde_json::{Value, json};

use crate::recipe::{base64, from_base64};
use crate::trace::{MAX_COLOURS, Params, ShapeFrom, Traced};

const BEGIN: &str = "<metadata id=\"edgeslicer-imagetrace\">";
const END: &str = "</metadata>";
const FORMAT: u32 = 1;
/// No longer name is one of a trace: it is part of an entry's name.
const LONGEST_GROUP: usize = 64;

/// The numbers of the dialog: key, least, most (ImageTraceDialog.cpp). What
/// a project says may be further out ([`Settings::within_limits`]).
pub const NUMBERS: [(&str, f64, f64); 6] = [
    ("blur", 0.0, 5.0),
    ("despeckle", 0.0, 10.0),
    ("detail", 0.1, 3.0),
    ("width", 1.0, 1000.0),
    ("depth", 0.05, 50.0),
    ("depth_step", 0.05, 20.0),
];
/// The longest sides a picture may be worked on at (`TRACE_RESOLUTIONS`).
pub const RESOLUTIONS: [usize; 5] = [256, 512, 1024, 1536, 2048];

/// All that is set in the dialog (`ImageTraceParams`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub trace: Params,
    /// The threshold set by hand, kept while [`Params::threshold`] has none.
    pub threshold: u8,
    /// How far the first level is raised, in mm.
    pub depth: f64,
    /// Stacked: how much further each next level is, in mm.
    pub depth_step: f64,
    /// Whether the project keeps a small copy of the picture.
    pub keep_picture: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            trace: Params::default(),
            threshold: 128,
            depth: 1.0,
            depth_step: 0.4,
            keep_picture: true,
        }
    }
}

const SHAPES: [(&str, ShapeFrom); 3] = [
    ("auto", ShapeFrom::Auto),
    ("alpha", ShapeFrom::Alpha),
    ("brightness", ShapeFrom::Brightness),
];

impl Settings {
    fn number(&mut self, key: &str) -> Option<&mut f64> {
        Some(match key {
            "blur" => &mut self.trace.blur,
            "despeckle" => &mut self.trace.despeckle,
            "detail" => &mut self.trace.detail,
            "width" => &mut self.trace.width,
            "depth" => &mut self.depth,
            "depth_step" => &mut self.depth_step,
            _ => return None,
        })
    }

    /// Within what a trace can be made with (`sanitize`).
    pub fn within_limits(mut self) -> Self {
        self.trace = self.trace.within_limits();
        self.depth = self.depth.clamp(0.01, 100.0);
        self.depth_step = self.depth_step.clamp(0.0, 50.0);
        self
    }

    /// Within what the dialog has controls for.
    pub fn for_dialog(mut self) -> Self {
        self = self.within_limits();
        for (key, least, most) in NUMBERS {
            if let Some(number) = self.number(key) {
                *number = number.clamp(least, most);
            }
        }
        let side = self.trace.max_side;
        self.trace.max_side = (RESOLUTIONS.into_iter())
            .min_by_key(|one| one.abs_diff(side))
            .unwrap_or(side);
        self
    }

    /// As a level's metadata has them, and the page.
    pub fn json(&self) -> Value {
        let t = &self.trace;
        let from = SHAPES.iter().find(|(_, from)| *from == t.shape_from);
        json!({
            "colors": t.colours,
            "shape_from": from.map_or("auto", |(name, _)| *name),
            "threshold": t.threshold.unwrap_or(self.threshold),
            "auto_threshold": t.threshold.is_none(),
            "invert": t.invert,
            "remove_background": t.remove_background,
            "blur": t.blur,
            "despeckle": t.despeckle,
            "detail": t.detail,
            "max_side": t.max_side,
            "width": t.width,
            "depth": self.depth,
            "layout": if t.stacked { "stacked" } else { "flat" },
            "depth_step": self.depth_step,
            "keep_source": self.keep_picture,
        })
    }

    /// What is missing or of another kind keeps its default. `None` for no
    /// object.
    pub fn from_json(json: &Value) -> Option<Self> {
        let of = json.as_object()?;
        let mut out = Self::default();
        for (key, ..) in NUMBERS {
            if let (Some(v), Some(own)) = (of.get(key).and_then(Value::as_f64), out.number(key)) {
                *own = v;
            }
        }
        let whole = |key: &str, least: f64, most: f64| -> Option<usize> {
            Some(of.get(key)?.as_f64()?.clamp(least, most) as usize)
        };
        let flag = |key: &str, usual: bool| of.get(key).and_then(Value::as_bool).unwrap_or(usual);
        let word = |key: &str| of.get(key).and_then(Value::as_str);
        let t = &mut out.trace;
        t.colours = whole("colors", 1.0, MAX_COLOURS as f64).unwrap_or(t.colours);
        t.max_side = whole("max_side", 64.0, 2048.0).unwrap_or(t.max_side);
        t.invert = flag("invert", t.invert);
        t.remove_background = flag("remove_background", t.remove_background);
        t.stacked = word("layout") == Some("stacked");
        if let Some((_, from)) = (SHAPES.iter()).find(|(name, _)| word("shape_from") == Some(name))
        {
            t.shape_from = *from;
        }
        if let Some(threshold) = whole("threshold", 0.0, 255.0) {
            out.threshold = threshold as u8;
        }
        t.threshold = (!flag("auto_threshold", true)).then_some(out.threshold);
        out.keep_picture = flag("keep_source", true);
        Some(out.within_limits())
    }

    /// How far a level is raised.
    pub fn depth_of(&self, level: usize) -> f64 {
        if self.trace.stacked {
            self.depth + level as f64 * self.depth_step
        } else {
            self.depth
        }
    }
}

/// What the drawing of a level says of its trace (`ImageTraceMeta`).
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub settings: Settings,
    /// The same for the levels of one trace, and no other's.
    pub group: String,
    /// The level's place among the `levels` there were, from 0.
    pub level: usize,
    pub levels: usize,
    pub colour: [u8; 3],
    /// How far the middle of its box is from the picture's, in mm, Y up.
    pub offset: [f64; 2],
    /// The whole picture, in mm.
    pub size: [f64; 2],
    /// A small copy of it, a PNG; empty where there is none.
    pub picture: Vec<u8>,
}

/// Whether a drawing says that it is a level, by its first words alone.
pub fn is_level(data: &[u8]) -> bool {
    let head = &data[..data.len().min(1024)];
    (head.windows(BEGIN.len())).any(|at| at == BEGIN.as_bytes())
}

/// Whether a word can name a trace: one that goes into an entry's name.
fn is_group(group: &str) -> bool {
    (1..=LONGEST_GROUP).contains(&group.len())
        && (group.bytes()).all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

impl Kept {
    /// Reads it of a drawing's file, without the picture; `None` for a
    /// drawing that is no traced level (`read_image_trace_meta`).
    pub fn read(data: &[u8]) -> Option<Self> {
        Self::read_all(data, false)
    }

    pub fn read_with_picture(data: &[u8]) -> Option<Self> {
        Self::read_all(data, true)
    }

    fn read_all(data: &[u8], picture: bool) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        let held = &text[text.find(BEGIN)? + BEGIN.len()..];
        let held = &held[..held.find(END)?];
        let json: Value = if held.contains('&') {
            // "&amp;" last: what it gives is not the start of another.
            let plain = [
                ("&lt;", "<"),
                ("&gt;", ">"),
                ("&quot;", "\""),
                ("&apos;", "'"),
            ]
            .iter()
            .fold(held.to_owned(), |text, (from, to)| text.replace(from, to))
            .replace("&amp;", "&");
            serde_json::from_str(&plain).ok()?
        } else {
            serde_json::from_str(held).ok()?
        };
        let group = json.get("group")?.as_str().filter(|word| is_group(word))?;
        let count = |key: &str, usual: usize, most: usize| -> usize {
            let held = json.get(key).and_then(Value::as_f64);
            held.map_or(usual, |v| v.clamp(0.0, most as f64) as usize)
        };
        let levels = count("layers", 1, MAX_COLOURS).max(1);
        let pair = |key: &str, least: f64, most: f64| -> [f64; 2] {
            let held = json.get(key).and_then(Value::as_array);
            match held.map(|held| held.iter().map(Value::as_f64).collect::<Vec<_>>()) {
                Some(held) if held.len() == 2 && held.iter().all(Option::is_some) => {
                    [0, 1].map(|k| held[k].unwrap_or(0.0).clamp(least, most))
                }
                _ => [0.0; 2],
            }
        };
        let colour = (json.get("color").and_then(Value::as_str))
            .and_then(|colour| {
                let digits = colour.strip_prefix('#').filter(|d| d.len() == 6)?;
                u32::from_str_radix(digits, 16).ok()
            })
            .map_or([0; 3], |v| [16, 8, 0].map(|by| (v >> by) as u8));
        Some(Self {
            settings: Settings::from_json(&json)?,
            group: group.to_owned(),
            level: count("layer", 0, levels - 1),
            levels,
            colour,
            offset: pair("offset", -1e4, 1e4),
            size: pair("size", 0.0, 1e4),
            picture: (json.get("source").filter(|_| picture))
                .and_then(|text| from_base64(text.as_str()?))
                .unwrap_or_default(),
        })
    }

    fn written(&self) -> String {
        let mut json = self.settings.json();
        json["format"] = json!(FORMAT);
        json["group"] = json!(self.group);
        json["layer"] = json!(self.level);
        json["layers"] = json!(self.levels);
        json["color"] = json!(hex(self.colour));
        json["offset"] = json!(self.offset);
        json["size"] = json!(self.size);
        if !self.picture.is_empty() {
            json["source"] = json!(base64(&self.picture));
        }
        // Numbers, base64 and plain words: nothing in it to escape.
        format!("{BEGIN}{json}{END}\n")
    }
}

/// "#RRGGBB" (`image_trace_color_to_hex`).
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// One level ready to be a part (`ImageTraceLayer`).
#[derive(Clone, Debug)]
pub struct LevelPart {
    pub colour: [u8; 3],
    /// In mm.
    pub depth: f64,
    /// How far it is moved from the middle of them all, in mm, Y up.
    pub offset: [f64; 2],
    /// Its drawing.
    pub data: Vec<u8>,
}

/// The levels as drawings, of the trace called `group`; `picture`, a small
/// copy as a PNG, goes into the first where the settings keep it.
pub fn parts(traced: &Traced, settings: &Settings, group: &str, picture: &[u8]) -> Vec<LevelPart> {
    let page = [traced.width, traced.height].map(|mm| (mm * 1000.0).round() as i64);
    let um = (UNITS_PER_MM / 1000.0) as Coord;
    (traced.levels.iter().enumerate())
        .map(|(at, level)| {
            let offset = match edge_text::extents(&level.shape) {
                Some((low, high)) => {
                    let off = |low: Coord, high: Coord, whole: i64| {
                        ((low + high) / 2 - whole * um / 2) as f64 / UNITS_PER_MM
                    };
                    // The drawing is Y down, the part Y up.
                    let down = off(low.y, high.y, page[1]);
                    [off(low.x, high.x, page[0]), 0.0 - down]
                }
                None => [0.0; 2],
            };
            let kept = Kept {
                settings: settings.clone(),
                group: group.to_owned(),
                level: at,
                levels: traced.levels.len(),
                colour: level.colour,
                offset,
                size: [traced.width, traced.height],
                picture: if at == 0 && settings.keep_picture {
                    picture.to_vec()
                } else {
                    Vec::new()
                },
            };
            let path = edge_svg::path(&level.shape, |p| [edge_svg::um(p.x), edge_svg::um(p.y)]);
            let body = format!(
                "<path fill=\"{}\" fill-rule=\"evenodd\" d=\"{path}\"/>",
                hex(level.colour)
            );
            LevelPart {
                colour: level.colour,
                depth: settings.depth_of(at),
                offset,
                data: edge_svg::page(page, &kept.written(), &body).into_bytes(),
            }
        })
        .collect()
}

/// The levels as layers of a DXF file, Y up from the picture's bottom left
/// corner, so that they stay in their places. One `names` has no name for
/// goes by its number and colour (`image_trace_dxf_layers`).
pub fn dxf_layers(traced: &Traced, names: &[String]) -> Vec<(String, Vec<ExPolygon>)> {
    let height = (traced.height * UNITS_PER_MM).round() as Coord;
    (traced.levels.iter().enumerate())
        .map(|(at, level)| {
            let mut shape = level.shape.clone();
            for region in &mut shape {
                for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
                    for p in &mut ring.points {
                        *p = Point2 {
                            x: p.x,
                            y: height - p.y,
                        };
                    }
                    // The way round it is kept.
                    ring.points.reverse();
                }
            }
            let named = names.get(at).filter(|name| !name.is_empty()).cloned();
            let name = named.unwrap_or_else(|| match traced.levels.len() {
                1 => "Trace".into(),
                _ => format!("Level {} {}", at + 1, hex(level.colour)),
            });
            (name, shape)
        })
        .collect()
}

/// The name of a level's part after the picture's (`image_trace_part_name`).
pub fn part_name(picture: &str, level: usize, levels: usize) -> String {
    if levels > 1 {
        format!("{picture} - {}", level + 1)
    } else {
        picture.to_owned()
    }
}

/// The picture's name of a part's (`trace_base_name`).
pub fn picture_name(part: &str, levels: usize) -> &str {
    match part.rsplit_once(" - ") {
        Some((name, number))
            if levels > 1 && !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()) =>
        {
            name
        }
        _ => part,
    }
}
