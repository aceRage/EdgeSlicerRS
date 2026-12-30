//! What is kept with an object made from a picture, so that it can be made
//! anew with other settings (ImageObjectRecipe.cpp): the tool's settings
//! and a small copy of the picture, on every object the tool made, in a
//! project as `Metadata/edgeslicer_image_objects.json`. A slicer that does
//! not know the file keeps the objects.
//!
//! The file can be anyone's: numbers out of range are brought into it, and
//! what makes no sense is left out piece by piece.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::cutter::Braces;
use crate::silhouette::Silhouette;
use crate::trace::{MAX_COLOURS, ShapeFrom};
use crate::{Levels, Made, OutlineError, boxes, clicker, cutter, silhouette};

/// `IMAGE_OBJECT_MAX_SOURCE_BYTES`: no larger copy of a picture is kept.
pub const MAX_PICTURE: usize = 4 << 20;
const VERSION: u32 = 1;
const MAX_NAME: usize = 200;
const MAX_INDEX: u32 = 15;
const MAX_OBJECTS: usize = 10_000;

/// `ImageObjectType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    CookieCutter,
    Box,
    Clicker,
}

const KINDS: [Kind; 3] = [Kind::CookieCutter, Kind::Box, Kind::Clicker];
const SHAPES: [ShapeFrom; 3] = [ShapeFrom::Auto, ShapeFrom::Alpha, ShapeFrom::Brightness];
const BRACES: [Braces; 3] = [Braces::Auto, Braces::Always, Braces::Never];

/// All that is set in the dialog (`ImageToObjectSettings`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub kind: Kind,
    /// How the shape is read when no picture is traced in colours.
    pub shape_from: ShapeFrom,
    pub threshold: u8,
    pub auto_threshold: bool,
    pub invert: bool,
    pub blur: f64,
    pub silhouette: silhouette::Params,
    /// A cookie cutter is turned over to be used.
    pub cutter_mirror: bool,
    pub cutter: cutter::Params,
    pub box_: boxes::Params,
    pub clicker: clicker::Params,
    /// The colours of the picture on the lid or cap: 0 for no picture,
    /// otherwise 2 to [`MAX_COLOURS`].
    pub picture_colours: u8,
    /// 0 is the default filament, 1 the first.
    pub body_filament: u8,
    pub level_filaments: [u8; MAX_COLOURS],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            kind: Kind::CookieCutter,
            shape_from: ShapeFrom::Auto,
            threshold: 128,
            auto_threshold: true,
            invert: false,
            blur: 1.0,
            silhouette: silhouette::Params::default(),
            cutter_mirror: true,
            cutter: cutter::Params::default(),
            box_: boxes::Params::default(),
            clicker: clicker::Params::default(),
            picture_colours: 3,
            body_filament: 0,
            level_filaments: [0; MAX_COLOURS],
        }
        .within_limits()
    }
}

/// A length or angle: the part of the file it is in, its key, and the
/// least and most it may be.
pub struct Number<'a> {
    pub section: &'static str,
    pub key: &'static str,
    pub value: &'a mut f64,
    pub least: f64,
    pub most: f64,
}

impl Settings {
    /// Every length and angle there is, with its limits.
    pub fn numbers(&mut self) -> Vec<Number<'_>> {
        let mut out = Vec::new();
        let mut add = |section, key, value, least, most| {
            out.push(Number {
                section,
                key,
                value,
                least,
                most,
            });
        };
        add("", "blur", &mut self.blur, 0.0, 5.0);
        let s = &mut self.silhouette;
        add("", "size", &mut s.longest_side, 10.0, 1000.0);
        add("", "close_gaps", &mut s.close_gaps, 0.0, 5.0);
        add("", "min_feature", &mut s.min_feature, 0.0, 10.0);
        let c = &mut self.cutter;
        add("cutter", "blade_height", &mut c.blade_height, 3.0, 100.0);
        add(
            "cutter",
            "blade_thickness",
            &mut c.blade_thickness,
            0.3,
            5.0,
        );
        add("cutter", "handle_width", &mut c.handle_width, 0.3, 30.0);
        add("cutter", "handle_height", &mut c.handle_height, 0.4, 20.0);
        add("cutter", "tip_width", &mut c.tip_width, 0.1, 5.0);
        add("cutter", "tip_height", &mut c.tip_height, 0.2, 20.0);
        add("cutter", "taper_step", &mut c.taper_step, 0.05, 2.0);
        add("cutter", "brace_width", &mut c.brace_width, 0.4, 20.0);
        add("cutter", "brace_spacing", &mut c.brace_spacing, 5.0, 500.0);
        let b = &mut self.box_;
        add("box", "height", &mut b.height, 3.0, 300.0);
        add("box", "wall", &mut b.wall, 0.4, 10.0);
        add("box", "floor", &mut b.floor, 0.2, 10.0);
        add("box", "chamfer", &mut b.chamfer, 0.0, 5.0);
        add("box", "lid_thickness", &mut b.lid_thickness, 0.4, 20.0);
        add("box", "lid_overhang", &mut b.lid_overhang, 0.0, 10.0);
        add("box", "lip_height", &mut b.lip_height, 0.4, 50.0);
        add("box", "lip_thickness", &mut b.lip_thickness, 0.4, 10.0);
        add("box", "clearance", &mut b.clearance, 0.0, 1.0);
        add("box", "decoration_depth", &mut b.decoration_depth, 0.1, 5.0);
        add(
            "box",
            "decoration_margin",
            &mut b.decoration_margin,
            0.0,
            10.0,
        );
        let k = &mut self.clicker;
        let [x, y] = &mut k.switch_offset;
        add("clicker", "body_height", &mut k.body_height, 9.0, 60.0);
        add("clicker", "floor", &mut k.floor, 0.2, 10.0);
        add("clicker", "chamfer", &mut k.chamfer, 0.0, 5.0);
        add("clicker", "socket_fit", &mut k.socket_fit, -0.2, 0.5);
        add("clicker", "stem_fit", &mut k.stem_fit, -0.1, 0.3);
        add("clicker", "switch_x", x, -200.0, 200.0);
        add("clicker", "switch_y", y, -200.0, 200.0);
        add("clicker", "cap_thickness", &mut k.cap_thickness, 0.4, 20.0);
        add("clicker", "cap_overhang", &mut k.cap_overhang, 0.0, 10.0);
        add(
            "clicker",
            "decoration_depth",
            &mut k.decoration_depth,
            0.1,
            5.0,
        );
        add(
            "clicker",
            "decoration_margin",
            &mut k.decoration_margin,
            0.0,
            10.0,
        );
        add(
            "clicker",
            "keyring_angle",
            &mut k.keyring_angle,
            -360.0,
            360.0,
        );
        out
    }

    fn switches(&mut self) -> [(&'static str, &'static str, &mut bool); 7] {
        [
            ("", "auto_threshold", &mut self.auto_threshold),
            ("", "invert", &mut self.invert),
            ("", "fill_holes", &mut self.silhouette.fill_holes),
            ("", "largest_only", &mut self.silhouette.largest_only),
            ("", "mirror", &mut self.cutter_mirror),
            ("cutter", "sharp_edge", &mut self.cutter.sharp_edge),
            ("clicker", "keyring", &mut self.clicker.keyring),
        ]
    }

    /// Every number within its limits, and what follows from others set
    /// (`clamp_image_object_settings`).
    pub fn within_limits(mut self) -> Self {
        for number in self.numbers() {
            // Also for what is no number.
            *number.value = number.value.max(number.least).min(number.most);
        }
        self.picture_colours = self.picture_colours.min(MAX_COLOURS as u8);
        if self.picture_colours == 1 {
            self.picture_colours = 0;
        }
        // A box is seen from above as the picture is; only the cutter is
        // turned over.
        self.silhouette.mirror = self.kind == Kind::CookieCutter && self.cutter_mirror;
        self.box_.decoration = self.picture_colours >= 2;
        self.clicker.decoration = self.picture_colours >= 2;
        self
    }

    /// `image_object_settings_to_json`.
    pub fn json(&self) -> Value {
        let mut out = json!({
            "version": VERSION,
            "type": (KINDS.iter().position(|k| *k == self.kind).unwrap_or(0)),
            "shape_from": (SHAPES.iter().position(|s| *s == self.shape_from).unwrap_or(0)),
            "threshold": self.threshold,
            "cutter": {
                "braces": (BRACES.iter().position(|b| *b == self.cutter.braces).unwrap_or(0)),
            },
            "box": {},
            "clicker": {},
            "picture_colors": self.picture_colours,
            "body_filament": self.body_filament,
            "level_filaments": self.level_filaments,
        });
        let mut own = self.clone();
        for number in own.numbers() {
            *at(&mut out, number.section, number.key) = json!(*number.value);
        }
        for (section, key, on) in own.switches() {
            *at(&mut out, section, key) = json!(*on);
        }
        out
    }

    /// The settings of a text's JSON object: what is missing or of another
    /// kind keeps its default. `None` for no object
    /// (`image_object_settings_from_json`).
    pub fn from_json(json: &Value) -> Option<Self> {
        let of = json.as_object()?;
        let mut out = Self::default();
        let inside = |section: &str, key: &str| -> Option<&Value> {
            match section {
                "" => of.get(key),
                _ => of.get(section)?.as_object()?.get(key),
            }
        };
        for number in out.numbers() {
            if let Some(v) = inside(number.section, number.key).and_then(Value::as_f64) {
                *number.value = v.clamp(number.least, number.most);
            }
        }
        for (section, key, on) in out.switches() {
            if let Some(v) = inside(section, key).and_then(Value::as_bool) {
                *on = v;
            }
        }
        let small = |section: &str, key: &str, most: u8| -> Option<u8> {
            whole(inside(section, key)?, 0, u32::from(most)).map(|v| v as u8)
        };
        if let Some(v) = small("", "type", 2) {
            out.kind = KINDS[usize::from(v)];
        }
        if let Some(v) = small("", "shape_from", 2) {
            out.shape_from = SHAPES[usize::from(v)];
        }
        if let Some(v) = small("cutter", "braces", 2) {
            out.cutter.braces = BRACES[usize::from(v)];
        }
        if let Some(v) = small("", "threshold", 255) {
            out.threshold = v;
        }
        if let Some(v) = small("", "picture_colors", MAX_COLOURS as u8) {
            out.picture_colours = v;
        }
        if let Some(v) = small("", "body_filament", 255) {
            out.body_filament = v;
        }
        if let Some(levels) = of.get("level_filaments").and_then(Value::as_array) {
            for (own, v) in out.level_filaments.iter_mut().zip(levels) {
                if let Some(v) = whole(v, 0, 255) {
                    *own = v as u8;
                }
            }
        }
        Some(out.within_limits())
    }

    /// Whether the picture's colours go on the object: a lid or a cap has
    /// them, a cutter none.
    pub fn in_colours(&self) -> bool {
        self.kind != Kind::CookieCutter && self.picture_colours >= 2
    }

    /// Makes the objects of a silhouette. `detail` as
    /// [`Silhouette::place`] gives the colour levels.
    pub fn make(&self, silhouette: &Silhouette, detail: &Levels) -> Result<Made, OutlineError> {
        let shape = &silhouette.shape;
        match self.kind {
            Kind::CookieCutter => cutter::make(shape, &self.cutter),
            Kind::Box => boxes::make(shape, detail, &self.box_),
            Kind::Clicker => clicker::make(shape, detail, &self.clicker),
        }
    }
}

fn at<'a>(json: &'a mut Value, section: &str, key: &str) -> &'a mut Value {
    match section {
        "" => &mut json[key],
        _ => &mut json[section][key],
    }
}

fn whole(value: &Value, least: u32, most: u32) -> Option<u32> {
    let v = value.as_f64()?.round();
    Some(v.clamp(f64::from(least), f64::from(most)) as u32)
}

/// `ImageObjectRecipe`: what an object was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// Objects made together (box and lid) share it: 8 to 64 digits 0 to 9
    /// and a to f.
    pub group: String,
    /// The object's place among them: 0 the cutter, base or body, 1 the
    /// lid or cap.
    pub index: u32,
    /// The picture's file name without its ending.
    pub name: String,
    pub settings: Settings,
    /// The small copy of the picture, a PNG; empty where it is not kept.
    pub picture: Arc<Vec<u8>>,
}

/// `is_valid_image_object_group`.
pub fn is_group(group: &str) -> bool {
    (8..=64).contains(&group.len())
        && (group.bytes()).all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// A group no other has: 32 digits at random.
pub fn new_group() -> String {
    use std::hash::{BuildHasher, RandomState};
    // Each is keyed at random by the standard library.
    let half = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{:016x}{:016x}", half(), half())
}

/// For each colour of the fine trace an object is made from, the one shown
/// to the user (from a small trace) that is nearest: the fine one can lack
/// a colour that was only specks, so the order does not tell. Its own place
/// where none is shown (`match_image_object_colors`).
pub fn match_colours(colours: &[[u8; 3]], shown: &[[u8; 3]]) -> Vec<usize> {
    (colours.iter().enumerate())
        .map(|(at, colour)| {
            let apart = |other: &[u8; 3]| -> u32 {
                (colour.iter().zip(other))
                    .map(|(a, b)| u32::from(a.abs_diff(*b)).pow(2))
                    .sum()
            };
            (0..shown.len())
                .min_by_key(|i| apart(&shown[*i]))
                .unwrap_or(at)
        })
        .collect()
}

/// The project's file: for each object of the model, in its order, its
/// recipe. `None` where no object has one
/// (`image_object_recipes_to_json`).
pub fn write<'a>(objects: impl IntoIterator<Item = Option<&'a Recipe>>) -> Option<String> {
    let mut list = Vec::new();
    let mut pictures = Map::new();
    for (at, recipe) in objects.into_iter().enumerate() {
        let Some(recipe) = recipe.filter(|recipe| is_group(&recipe.group)) else {
            continue;
        };
        list.push(json!({
            "object": at + 1,
            "group": recipe.group,
            "index": recipe.index,
            "name": recipe.name,
            "settings": recipe.settings.json(),
        }));
        // Once for all of a group.
        let kept = !recipe.picture.is_empty() && recipe.picture.len() <= MAX_PICTURE;
        if kept && !pictures.contains_key(&recipe.group) {
            pictures.insert(recipe.group.clone(), json!(base64(&recipe.picture)));
        }
    }
    (!list.is_empty())
        .then(|| json!({ "version": VERSION, "objects": list, "images": pictures }).to_string())
}

/// Reads the project's file: the object's place in the model, from 1, and
/// its recipe (`image_object_recipes_from_json`).
pub fn read(text: &[u8]) -> BTreeMap<usize, Recipe> {
    let mut out = BTreeMap::new();
    let Ok(root) = serde_json::from_slice::<Value>(text) else {
        return out;
    };
    let Some(list) = root.get("objects").and_then(Value::as_array) else {
        return out;
    };
    let mut pictures: BTreeMap<&str, Arc<Vec<u8>>> = BTreeMap::new();
    for (group, text) in root
        .get("images")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(png) = text.as_str().and_then(from_base64)
            && is_group(group)
        {
            pictures.insert(group, Arc::new(png));
        }
    }
    for entry in list {
        if out.len() >= MAX_OBJECTS {
            break;
        }
        let object = entry.get("object").and_then(|v| whole(v, 0, 1_000_000));
        let group = entry.get("group").and_then(Value::as_str);
        let settings = entry.get("settings").and_then(Settings::from_json);
        let (Some(object @ 1..), Some(group), Some(settings)) = (object, group, settings) else {
            continue;
        };
        if !is_group(group) {
            continue;
        }
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        out.entry(object as usize).or_insert_with(|| Recipe {
            group: group.to_owned(),
            index: (entry.get("index"))
                .and_then(|v| whole(v, 0, MAX_INDEX))
                .unwrap_or(0),
            name: if name.len() > MAX_NAME { "" } else { name }.to_owned(),
            settings,
            picture: pictures.get(group).cloned().unwrap_or_default(),
        });
    }
    out
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let v = (0..3).fold(0u32, |v, i| v << 8 | u32::from(*three.get(i).unwrap_or(&0)));
        for i in 0..4 {
            if i <= three.len() {
                out.push(char::from(DIGITS[(v >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `None` for what is not base64, or is nothing, or more than
/// [`MAX_PICTURE`].
pub(crate) fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.is_empty() || !text.len().is_multiple_of(4) || text.len() / 4 * 3 > MAX_PICTURE + 2 {
        return None;
    }
    // Padding is only at the very end.
    let ends = text.iter().rev().take_while(|c| **c == b'=').count();
    if ends > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for four in text[..text.len() - ends].chunks(4) {
        let mut v = 0;
        for i in 0..4 {
            let digit = match four.get(i) {
                Some(c @ b'A'..=b'Z') => c - b'A',
                Some(c @ b'a'..=b'z') => c - b'a' + 26,
                Some(c @ b'0'..=b'9') => c - b'0' + 52,
                Some(b'+') => 62,
                Some(b'/') => 63,
                Some(_) => return None,
                None => 0,
            };
            v = v << 6 | u32::from(digit);
        }
        out.extend(&v.to_be_bytes()[1..four.len()]);
    }
    (out.len() <= MAX_PICTURE).then_some(out)
}
