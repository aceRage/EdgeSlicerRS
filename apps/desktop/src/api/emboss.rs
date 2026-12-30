//! The Text tool ("Emboss" [T], Gizmos/GLGizmoEmboss.cpp): the fonts it
//! offers, a text part's description for the page to edit, and the edits
//! that add a text and make it again (`edge_engine::emboss`).
//!
//! Fonts. The reference lists the fonts the system has (wxWidgets'
//! `wxFontEnumerator`, Facenames in GLGizmoEmboss.cpp) and, on Linux and
//! Windows, the fonts it bundles (Label.cpp `initSysFont` registers
//! HarmonyOS Sans SC and NanumGothic as private fonts; not on macOS);
//! a symbol a font lacks comes from its bundled
//! `NotoSansSymbols2-Subset.ttf`. Here:
//! - the system's fonts are read from the platform's standard font
//!   folders only ([`system_dirs`]), never from the network. Each file is
//!   untrusted input: only its table directory and a few small tables are
//!   read to list it (`edge_text::scan_file`), a file over 64 MB is not
//!   read, a font whose tables do not hold together is left out and
//!   counted, never a crash. What `ttf-parser` cannot draw is left out:
//!   CFF2 (variable OpenType) outlines, bitmap and colour fonts. Families
//!   whose name starts with a dot (macOS's hidden system faces) are not
//!   listed, as the system's own list leaves them out;
//! - of the bundled fonts, only those with a licence beside them in the
//!   reference's `resources/fonts` are offered: NanumGothic (`OFL.txt`),
//!   and the symbol fallback (`OFL-NotoSansSymbols2.txt`). HarmonyOS Sans
//!   SC and Noto Sans KR have no licence file there and are not offered;
//! - the page is given names and shapes, never a file's place.
//!
//! The style. The reference's first style is "NORMAL": wx's normal font,
//! Helvetica on macOS where it is installed, at its point size taken as
//! mm (13 on macOS), one mm deep (GLGizmoEmboss.cpp
//! `create_default_styles`, WxFontUtils.cpp `create_emboss_style`). The
//! style list itself (saving, renaming, other styles) is not here yet.
//!
//! How a font is written in a project: on macOS as the reference does,
//! a wx font descriptor (`wxFontDescriptor_MacOsX`, wx's version 2: the
//! font's PostScript name and size as a property list) and the face name,
//! style and weight wx would give it; elsewhere, and for a bundled font,
//! only the file's name (`file_name`). A project's text is matched to a
//! font here by that descriptor's PostScript name, then the face name
//! with its weight and style, then the file's name.
//!
//! A file with several fonts (a collection, `.ttc`). The reference finds
//! the file by the descriptor and then draws with the font of it that
//! `collection` numbers, the first without one, whatever face the
//! descriptor names (`WxFontUtils::create_font_file`, Emboss.cpp's
//! `font_index`); there the person picks the number by hand
//! ("Collection"). Here a face is picked by its name, and its number is
//! written with it, so that the reference draws the same face; and a text
//! read is drawn with the font its number names, as it was made.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use edge_engine::{
    EmbossBend, PartKind, TextConfiguration, TextVolume, Transform,
    emboss::{self, TextFonts},
};
use edge_text::{FaceInfo, Font};
use serde_json::{Value, json};

use super::{File, Session, edit::push_step, i18n::tr, lock, needed, scene::Stage, text, whole};

mod inline;

/// The calls answered here.
pub(super) const JSON: [&str; 8] = [
    "text_fonts",
    "text_font_preview",
    "text_part",
    "text_lines",
    "text_edit",
    "text_shapes",
    "text_insert",
    "text_box_font",
];

/// The default text (GLGizmoEmboss.cpp `init_create`).
const DEFAULT_TEXT: &str = "Embossed text";

/// The default style's name (`create_default_styles`).
const DEFAULT_STYLE: &str = "NORMAL";

/// The point size of wx's normal font, which the default style takes as
/// its height in mm: the system font's 13 points on macOS. Elsewhere not
/// measured: wx's normal font is 9 points on Windows, 10 on most Linux.
#[cfg(target_os = "macos")]
const DEFAULT_SIZE: f32 = 13.0;
#[cfg(target_os = "windows")]
const DEFAULT_SIZE: f32 = 9.0;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const DEFAULT_SIZE: f32 = 10.0;

/// The bundled fonts offered, each with the licence that must be beside
/// it in the reference's resources.
const BUNDLED: [(&str, &str); 2] = [
    ("NanumGothic-Regular.ttf", "OFL.txt"),
    ("NanumGothic-Bold.ttf", "OFL.txt"),
];

/// The symbol fallback and its licence (FontFallback.cpp
/// `bundled_symbol_font_path`).
const FALLBACK: (&str, &str) = ("NotoSansSymbols2-Subset.ttf", "OFL-NotoSansSymbols2.txt");

/// How deep the font folders are walked.
const MAX_DEPTH: usize = 6;

/// One font of the list.
#[derive(Clone, Debug)]
pub(super) struct Face {
    pub info: FaceInfo,
    path: PathBuf,
    index: u32,
    bundled: bool,
}

impl Face {
    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// The fonts found, and what was left out.
#[derive(Debug, Default)]
pub(super) struct FontList {
    pub faces: Vec<Face>,
    /// Why each font left out was, for the trace and the count shown.
    pub skipped: Vec<String>,
}

/// The fonts the session has found and read.
#[derive(Default)]
pub(super) struct Fonts {
    list: Option<Arc<FontList>>,
    /// The folders read in place of the system's (tests).
    dirs: Option<Vec<PathBuf>>,
    /// Fonts read whole, by their place in the list.
    read: HashMap<usize, Arc<Font>>,
    fallback: Option<Option<Arc<Font>>>,
    /// The library of drawings to put into texts.
    drawings: Option<Arc<emboss::DrawingLibrary>>,
    /// The SVGs the person chose for texts since the program was started
    /// (`m_session_svgs`).
    own: Vec<inline::Own>,
    /// The surface the last text that follows it was cut from, and what it
    /// was made of: made again only when the other parts or the text's
    /// frame change, not on each keystroke.
    surface: Option<(emboss::SurfaceKey, Arc<emboss::Surface>)>,
}

/// The platform's standard font folders. Only macOS's are checked; the
/// Windows and Linux ones are written from the platforms' documentation
/// and are untested.
pub(super) fn system_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = &home {
            dirs.push(home.join("Library/Fonts"));
        }
    } else if cfg!(target_os = "windows") {
        if let Some(windir) = std::env::var_os("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    } else {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = &home {
            dirs.push(home.join(".local/share/fonts"));
            dirs.push(home.join(".fonts"));
        }
    }
    dirs
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            )
        })
}

/// Every font file under `dir`, at most [`MAX_DEPTH`] folders down, in a
/// fixed order; links are not followed.
fn font_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut found: Vec<_> = entries.flatten().collect();
    found.sort_by_key(|entry| entry.file_name());
    for entry in found {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth < MAX_DEPTH {
            font_files(&path, depth + 1, out);
        } else if kind.is_file() && is_font_file(&path) {
            out.push(path);
        }
    }
}

/// The fonts in `dirs` (the system's) and the bundled ones in `bundled`
/// (the reference's `resources/fonts`), sorted by family, weight and
/// slant.
pub(super) fn find_fonts(dirs: &[PathBuf], bundled: Option<&Path>) -> FontList {
    let mut list = FontList::default();
    let add = |path: &Path, is_bundled: bool, list: &mut FontList| match edge_text::scan_file(
        path,
        &mut list.skipped,
    ) {
        Ok(faces) => list.faces.extend(faces.into_iter().filter_map(|face| {
            (!face.info.family.starts_with('.')).then(|| Face {
                info: face.info,
                path: path.to_owned(),
                index: face.index,
                bundled: is_bundled,
            })
        })),
        Err(why) => list.skipped.push(why.to_string()),
    };
    if let Some(dir) = bundled {
        for (file, licence) in BUNDLED {
            if dir.join(licence).is_file() {
                add(&dir.join(file), true, &mut list);
            }
        }
    }
    let mut files = Vec::new();
    for dir in dirs {
        font_files(dir, 0, &mut files);
    }
    for file in files {
        add(&file, false, &mut list);
    }
    list.faces.sort_by(|a, b| {
        (
            a.info.family.to_lowercase(),
            a.bundled,
            a.info.italic,
            a.info.weight,
            &a.info.style,
        )
            .cmp(&(
                b.info.family.to_lowercase(),
                b.bundled,
                b.info.italic,
                b.info.weight,
                &b.info.style,
            ))
    });
    list
}

/// wx's name of a weight (WxFontUtils.cpp `type_to_weight`), none for the
/// normal one, which is not written.
fn wx_weight(weight: u16) -> Option<&'static str> {
    Some(match weight {
        0..=149 => "thin",
        150..=249 => "extraLight",
        250..=349 => "light",
        350..=449 => return None,
        450..=549 => "medium",
        550..=649 => "semibold",
        650..=749 => "bold",
        750..=849 => "extraBold",
        850..=949 => "heavy",
        _ => "extraHeavy",
    })
}

/// The weight a wx name stands for.
fn weight_of(name: &str) -> u16 {
    match name {
        "thin" => 100,
        "extraLight" => 200,
        "light" => 300,
        "medium" => 500,
        "semibold" => 600,
        "bold" => 700,
        "extraBold" => 800,
        "heavy" => 900,
        "extraHeavy" => 1000,
        _ => 400,
    }
}

/// wx's version 2 descriptor of a font on macOS (wx `osx/carbon/font.cpp`
/// `wxNativeFontInfo::ToString`): underline, strikethrough, the encoding
/// (`wxFONTENCODING_SYSTEM`, as GLGizmoEmboss.cpp asks for), and the
/// font descriptor's attributes as a property list.
fn mac_descriptor(postscript: &str, size: f32) -> String {
    let escaped = postscript
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "2;0;0;-1;<plist version=\"1.0\">\n<dict>\n<key>NSFontNameAttribute</key>\n<string>{escaped}</string>\n<key>NSFontSizeAttribute</key>\n<real>{}</real>\n</dict>\n</plist>\n",
        edge_engine::g17(f64::from(size))
    )
}

/// The PostScript name a wx descriptor written on macOS names: the
/// property list's `NSFontNameAttribute` (version 2), or the eighth field
/// (versions 0 and 1).
fn descriptor_postscript(descriptor: &str) -> Option<String> {
    if descriptor.starts_with("2;") {
        let at = descriptor.find("<key>NSFontNameAttribute</key>")?;
        let rest = &descriptor[at..];
        let start = rest.find("<string>")? + "<string>".len();
        let end = rest[start..].find("</string>")? + start;
        Some(
            rest[start..end]
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        )
    } else {
        descriptor
            .split(';')
            .nth(7)
            .map(str::to_owned)
            .filter(|name| !name.is_empty())
    }
}

impl FontList {
    /// The font a project's text was written with, when it is here
    /// (`get_installed_face_name`, `load_wxFont`): the file by its
    /// descriptor, then the font of it the text's `collection` numbers.
    fn find(&self, config: &TextConfiguration) -> Option<usize> {
        let at = self.find_described(config)?;
        let index = config.collection.unwrap_or(0);
        let path = &self.faces[at].path;
        let numbered =
            (self.faces.iter()).position(|face| face.index == index && face.path == *path);
        // A number the file has no font for, or one that is not listed:
        // the font the descriptor names.
        Some(numbered.unwrap_or(at))
    }

    /// The numbers that tell the faces' files apart, for each face.
    fn files(&self) -> Vec<usize> {
        let mut seen: HashMap<&Path, usize> = HashMap::new();
        (self.faces.iter())
            .map(|face| {
                let next = seen.len();
                *seen.entry(&face.path).or_insert(next)
            })
            .collect()
    }

    /// The face a project's text describes.
    fn find_described(&self, config: &TextConfiguration) -> Option<usize> {
        if config.descriptor_type == edge_engine::DescriptorType::Mac
            && let Some(postscript) = descriptor_postscript(&config.font_descriptor)
            && let Some(at) = self
                .faces
                .iter()
                .position(|face| face.info.postscript == postscript)
        {
            return Some(at);
        }
        if let Some(face_name) = &config.face_name {
            let weight = config.weight.as_deref().map_or(400, weight_of);
            let italic = config.style.is_some();
            let best = self
                .faces
                .iter()
                .enumerate()
                .filter(|(_, face)| face.info.family.eq_ignore_ascii_case(face_name))
                .min_by_key(|(_, face)| {
                    (
                        face.info.italic != italic,
                        face.info.weight.abs_diff(weight),
                        face.bundled,
                    )
                });
            if let Some((at, _)) = best {
                return Some(at);
            }
        }
        if config.descriptor_type == edge_engine::DescriptorType::FileName {
            let name = Path::new(&config.font_descriptor)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            return self.faces.iter().position(|face| face.file_name() == name);
        }
        None
    }

    /// The default style's font (`create_default_styles`): Helvetica on
    /// macOS, else the first family; its regular face.
    fn default_face(&self) -> Option<usize> {
        let regular = |family: &str| {
            self.faces
                .iter()
                .enumerate()
                .filter(|(_, face)| face.info.family == family && !face.info.italic)
                .min_by_key(|(_, face)| face.info.weight.abs_diff(400))
                .map(|(at, _)| at)
        };
        cfg!(target_os = "macos")
            .then(|| regular("Helvetica"))
            .flatten()
            .or_else(|| {
                let first = self.faces.iter().find(|face| !face.bundled)?;
                regular(&first.info.family.clone())
            })
            .or_else(|| (!self.faces.is_empty()).then_some(0))
    }
}

/// A style as the page sends it, made into a project's description of
/// the text, keeping what `kept` (the text it edits) had that the page
/// does not set.
fn configuration(
    style: &Value,
    face: &Face,
    kept: Option<&TextConfiguration>,
) -> Result<TextConfiguration, String> {
    let number = |key: &str| style.get(key).and_then(Value::as_f64);
    let size = number("size").ok_or("size was not given")? as f32;
    let optional_int = |key: &str| {
        number(key)
            .map(|value| value.round() as i32)
            .filter(|value| *value != 0)
    };
    let optional_float = |key: &str| {
        number(key)
            .map(|value| value as f32)
            .filter(|value| value.abs() > f32::EPSILON)
    };
    let mut config = kept.cloned().unwrap_or_else(|| TextConfiguration {
        style_name: DEFAULT_STYLE.into(),
        ..TextConfiguration::default()
    });
    config.text = style
        .get("text")
        .and_then(Value::as_str)
        .ok_or("text was not given")?
        .to_owned();
    config.size_in_mm = size;
    // The limits of GLGizmoEmboss.cpp `limits`.
    config.char_gap = optional_int("char_gap").map(|gap| gap.clamp(-20000, 20000));
    config.line_gap = optional_int("line_gap").map(|gap| gap.clamp(-20000, 20000));
    config.boldness = optional_float("boldness").map(|value| value.clamp(-5e5, 5e5));
    config.skew = optional_float("skew").map(|value| value.clamp(-100.0, 100.0));
    config.horizontal = match style.get("horizontal").and_then(Value::as_str) {
        Some("left") => edge_engine::HorizontalAlign::Left,
        Some("right") => edge_engine::HorizontalAlign::Right,
        _ => edge_engine::HorizontalAlign::Center,
    };
    config.vertical = match style.get("vertical").and_then(Value::as_str) {
        Some("top") => edge_engine::VerticalAlign::Top,
        Some("bottom") => edge_engine::VerticalAlign::Bottom,
        _ => edge_engine::VerticalAlign::Center,
    };
    config.per_glyph = style.get("per_glyph").and_then(Value::as_bool) == Some(true);
    // The first is written as none (`draw_advanced`).
    config.collection = (face.index > 0).then_some(face.index);
    config.face_name = Some(face.info.family.clone());
    config.style = face.info.italic.then(|| "italic".to_owned());
    config.weight = wx_weight(face.info.weight).map(str::to_owned);
    config.family = None;
    if cfg!(target_os = "macos") && !face.bundled {
        config.descriptor_type = edge_engine::DescriptorType::Mac;
        config.font_descriptor = mac_descriptor(&face.info.postscript, size);
    } else {
        // Only the file's name, as the reference stores a file's path
        // ("for privacy: only filename is stored into .3mf").
        config.descriptor_type = edge_engine::DescriptorType::FileName;
        config.font_descriptor = face.file_name();
    }
    Ok(config)
}

/// A style of the page made from a description, for the panel.
fn style_of(volume: &TextVolume) -> Value {
    let (config, shape) = (&volume.text, &volume.shape);
    json!({
        "text": config.text,
        "size": config.size_in_mm,
        "depth": shape.depth,
        "char_gap": config.char_gap.unwrap_or(0),
        "line_gap": config.line_gap.unwrap_or(0),
        "boldness": config.boldness.unwrap_or(0.0),
        "skew": config.skew.unwrap_or(0.0),
        "horizontal": match config.horizontal {
            edge_engine::HorizontalAlign::Left => "left",
            edge_engine::HorizontalAlign::Center => "center",
            edge_engine::HorizontalAlign::Right => "right",
        },
        "vertical": match config.vertical {
            edge_engine::VerticalAlign::Top => "top",
            edge_engine::VerticalAlign::Center => "middle",
            edge_engine::VerticalAlign::Bottom => "bottom",
        },
        "inline": inline::shown(config),
        "per_glyph": config.per_glyph,
        "use_surface": shape.use_surface,
        "curve": shape.bend.as_ref().map(curve_shown),
    })
}

/// A curve as the page has it: by its angle or its radius, that figure,
/// "Smile" for "Arch", and "Rigid" for "Bent".
fn curve_shown(bend: &EmbossBend) -> Value {
    let (by, amount) = match (bend.radius, bend.angle) {
        (Some(radius), _) => ("radius", radius),
        (None, angle) => ("angle", angle.unwrap_or(0.0)),
    };
    json!({ "by": by, "amount": amount, "inside": bend.inside, "rigid": bend.rigid })
}

/// The curve of a style, in the limits of the reference's fields; none for
/// straight text.
fn curve_of(style: &Value) -> Result<Option<EmbossBend>, String> {
    let Some(curve) = style.get("curve").filter(|curve| !curve.is_null()) else {
        return Ok(None);
    };
    let amount = curve
        .get("amount")
        .and_then(Value::as_f64)
        .ok_or("a curve needs its amount")? as f32;
    let is = |key: &str| curve.get(key).and_then(Value::as_bool) == Some(true);
    let (angle, radius) = match text(curve, "by") {
        Some("angle") => (Some(amount.clamp(0.0, 359.0)), None),
        Some("radius") => (None, Some(amount.clamp(0.1, 10_000.0))),
        _ => return Err("a curve is by its angle or its radius".to_owned()),
    };
    Ok(Some(EmbossBend {
        angle,
        radius,
        inside: is("inside"),
        rigid: is("rigid"),
    }))
}

/// The angle a curve starts with where nothing round is under the text
/// (`CURVE_DEFAULT_ANGLE`).
const CURVE_ANGLE: f32 = 120.0;

pub(super) fn kind_of(name: Option<&str>) -> Result<PartKind, String> {
    Ok(match name {
        None | Some("part") => PartKind::Normal,
        Some("negative") => PartKind::Negative,
        Some("modifier") => PartKind::Modifier,
        Some(other) => return Err(format!("text cannot be a part of the kind {other}")),
    })
}

pub(super) fn kind_name(kind: PartKind) -> &'static str {
    match kind {
        PartKind::Negative => "negative",
        PartKind::Modifier => "modifier",
        _ => "part",
    }
}

/// Shapes in mm as SVG path data, Y up made Y down, and the box round
/// them: how a font's sample is drawn in the list.
pub(super) fn path_data(shapes: &[edge_geom::ExPolygon], scale: f64) -> (String, [f64; 4]) {
    use std::fmt::Write as _;
    let mut d = String::new();
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for region in shapes {
        for ring in region.rings() {
            for (at, p) in ring.points.iter().enumerate() {
                let (x, y) = (p.x as f64 * scale, -(p.y as f64) * scale);
                low = [low[0].min(x), low[1].min(y)];
                high = [high[0].max(x), high[1].max(y)];
                let _ = write!(d, "{}{x:.2} {y:.2}", if at == 0 { "M" } else { "L" });
            }
            d.push('Z');
        }
    }
    if d.is_empty() {
        return (d, [0.0; 4]);
    }
    (d, [low[0], low[1], high[0] - low[0], high[1] - low[1]])
}

impl Session {
    pub(super) fn emboss_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "text_fonts" => self.text_fonts(),
            "text_font_preview" => self.text_font_preview(args),
            "text_part" => self.text_part(args),
            "text_lines" => self.text_lines(args),
            "text_edit" => self.text_edit(args),
            "text_shapes" => self.text_shapes(args),
            "text_insert" => self.text_insert(args),
            "text_box_font" => self.text_box_font(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The reference's `resources/fonts`, beside the profiles.
    fn fonts_dir(&self) -> Option<PathBuf> {
        self.resources_dir().map(|dir| dir.join("fonts"))
    }

    /// The reference's resources, which the profiles are read from.
    pub(super) fn resources_dir(&self) -> Option<PathBuf> {
        let state = lock(&self.state);
        let library = state.library.as_ref()?;
        library.dir().parent().map(Path::to_owned)
    }

    /// The fonts, found once a run (the reference enumerates the system's
    /// when the tool first opens).
    fn font_list(&self) -> Arc<FontList> {
        if let Some(list) = lock(&self.fonts).list.clone() {
            return list;
        }
        let bundled = self.fonts_dir();
        let dirs = lock(&self.fonts).dirs.clone().unwrap_or_else(system_dirs);
        let list = Arc::new(find_fonts(&dirs, bundled.as_deref()));
        if self.traced {
            for why in &list.skipped {
                eprintln!("font left out: {why}");
            }
        }
        lock(&self.fonts).list.get_or_insert(list).clone()
    }

    /// Font `at` of the list, read whole.
    fn font(&self, at: usize) -> Result<Arc<Font>, String> {
        if let Some(font) = lock(&self.fonts).read.get(&at) {
            return Ok(font.clone());
        }
        let list = self.font_list();
        let face = list
            .faces
            .get(at)
            .ok_or_else(|| format!("there is no font {at}"))?;
        let data = edge_text::read_font_file(&face.path).map_err(|e| e.to_string())?;
        let font = Font::from_shared(Arc::new(data), face.index, &face.info.full)
            .map_err(|e| e.to_string())?;
        let font = Arc::new(font);
        lock(&self.fonts).read.insert(at, font.clone());
        Ok(font)
    }

    /// Reads the fonts of `dirs` in place of the system's, from the next
    /// list on.
    #[cfg(test)]
    pub(super) fn use_font_dirs(&self, dirs: Vec<PathBuf>) {
        let mut fonts = lock(&self.fonts);
        *fonts = Fonts::default();
        fonts.dirs = Some(dirs);
    }

    /// The surface a text in `object` (`part` once it is there) standing at
    /// `frame` is cut from: the one kept when it is of the same parts and
    /// frame, else made and kept. None when the object has no other
    /// printed part that bounds a volume.
    pub(super) fn text_surface(
        &self,
        model: &edge_engine::Model,
        object: u64,
        part: Option<u64>,
        frame: &Transform,
    ) -> Result<Option<Arc<emboss::Surface>>, String> {
        let key = model
            .emboss_surface_key(object, part, frame)
            .map_err(|e| e.to_string())?;
        if let Some((held, surface)) = &lock(&self.fonts).surface
            && *held == key
        {
            return Ok(Some(surface.clone()));
        }
        let Some(surface) = key.surface().map(Arc::new) else {
            return Ok(None);
        };
        lock(&self.fonts).surface = Some((key, surface.clone()));
        Ok(Some(surface))
    }

    /// The bundled symbol font, when it is there with its licence.
    fn fallback(&self) -> Option<Arc<Font>> {
        if let Some(fallback) = lock(&self.fonts).fallback.clone() {
            return fallback;
        }
        let font = self.fonts_dir().and_then(|dir| {
            dir.join(FALLBACK.1)
                .is_file()
                .then(|| Font::open(&dir.join(FALLBACK.0)).ok().map(Arc::new))
                .flatten()
        });
        lock(&self.fonts).fallback = Some(font.clone());
        font
    }

    /// `text_fonts`: the families, each with its faces (by number, with
    /// their style, weight and slant), which is the default, and how many
    /// fonts were left out.
    fn text_fonts(&self) -> Result<Value, String> {
        let list = self.font_list();
        let files = list.files();
        let mut families: Vec<Value> = Vec::new();
        let mut current: Option<(String, bool)> = None;
        for (at, face) in list.faces.iter().enumerate() {
            let key = (face.info.family.clone(), face.bundled);
            if current.as_ref() != Some(&key) {
                families.push(
                    json!({ "name": face.info.family, "bundled": face.bundled, "faces": [] }),
                );
                current = Some(key);
            }
            if let Some(Value::Array(faces)) = families
                .last_mut()
                .and_then(|family| family.get_mut("faces"))
            {
                faces.push(json!({
                    "id": at,
                    "file": files[at],
                    "number": face.index,
                    "full": face.info.full,
                    "style": face.info.style,
                    "weight": face.info.weight,
                    "italic": face.info.italic,
                    "ascent": face.info.ascent,
                    "units_per_em": face.info.units_per_em,
                }));
            }
        }
        Ok(json!({
            "families": families,
            "default": list.default_face(),
            "skipped": list.skipped.len(),
            "style": {
                "text": tr(DEFAULT_TEXT),
                "size": DEFAULT_SIZE,
                "depth": 1.0,
                "char_gap": 0, "line_gap": 0, "boldness": 0.0, "skew": 0.0,
                "horizontal": "center", "vertical": "middle",
                "per_glyph": false, "use_surface": false, "inline": [],
            },
        }))
    }

    /// `text_font_preview`: a font's family name (or `text`) drawn in it,
    /// as SVG path data in mm with the box round it.
    fn text_font_preview(&self, args: &Value) -> Result<Value, String> {
        let at = whole(args, "face")? as usize;
        let font = self.font(at)?;
        let list = self.font_list();
        let sample = text(args, "text").unwrap_or(&list.faces[at].info.family);
        // Thirty letters at most, as a sample.
        let sample: String = sample.chars().take(30).collect();
        let mut prop = edge_text::FontProp::new(10.0);
        prop.horizontal = edge_text::HorizontalAlign::Left;
        let shapes =
            edge_text::text_to_shapes(&font, None, &sample, &prop).map_err(|e| e.to_string())?;
        let (d, view) = path_data(&shapes, edge_text::shape_scale(&font, &prop));
        Ok(json!({ "face": at, "d": d, "box": view }))
    }

    /// `text_part`: what a text part is, for the panel: its style, the
    /// font found for it (none when it is not here: the reference's
    /// "unknown font", only the font can be chosen then), its kind, its
    /// turn about its own Z in degrees as the panel shows it (clockwise)
    /// and its distance from the surface, and what of it cannot be made
    /// here yet.
    fn text_part(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let model = &file.model;
        let volume = model
            .text_of(object, part)
            .map_err(|e| e.to_string())?
            .ok_or("that part is not text")?;
        let at = model
            .objects()
            .iter()
            .position(|held| held.id() == object)
            .ok_or("there is no such object")?;
        let index = model.objects()[at]
            .shape()
            .part_ids()
            .iter()
            .position(|id| *id == part)
            .ok_or("there is no such part")?;
        let kind = model.objects()[at].shape().parts()[index].kind;
        let frame = model
            .emboss_frame(object, part)
            .map_err(|e| e.to_string())?;
        // The copy the panel was opened on: each stands its own way.
        let copies = model.objects()[at].copies();
        let copy = (args.get("copy").and_then(Value::as_u64))
            .filter(|id| copies.iter().any(|copy| copy.id() == *id))
            .or_else(|| copies.first().map(|copy| copy.id()));
        let angle = copy
            .and_then(|copy| model.emboss_angle(stage.bed().as_ref(), copy, &frame).ok())
            .unwrap_or(0.0);
        let distance = copy.and_then(|copy| {
            model
                .emboss_distance(stage.bed().as_ref(), object, part, copy)
                .ok()
                .flatten()
        });
        let face = self.font_list().find(&volume.text);
        let only_part = model
            .is_only_printed_part(object, part)
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "object": object,
            "part": part,
            "style": style_of(&volume),
            "face": face,
            "face_name": volume.text.face_name,
            "kind": kind_name(kind),
            "only_part": only_part,
            "angle": -angle.to_degrees(),
            "distance": distance,
            // Drawings among the letters that nothing is shown for.
            "lost": inline::lost(&volume.text, &self.drawings()),
        }))
    }

    /// `text_lines`: what is drawn of a text while the tool is open, as
    /// lines in the scene, each its two ends in one list of numbers, and
    /// what is said of its curve. For a text placed letter by letter the
    /// outlines its lines are laid along (`TextLinesModel`); for a curved
    /// one its circle and the middle of it (`render_bend_overlay`): in the
    /// text's plane, with "Use surface" set on the object, or as the letters
    /// were set out on it.
    fn text_lines(&self, args: &Value) -> Result<Value, String> {
        let fail = |error: edge_engine::Failure| error.to_string();
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let model = &file.model;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let volume = model
            .text_of(object, part)
            .map_err(|e| e.to_string())?
            .ok_or("that part is not text")?;
        let curve = volume.shape.bend;
        let at = self.font_list().find(&volume.text);
        let mut answer = json!({ "lines": [], "curve": null });
        let (true, Some(at)) = (volume.text.per_glyph || curve.is_some(), at) else {
            return Ok(answer);
        };
        let font = self.font(at)?;
        let fallback = self.fallback();
        let drawings = self.drawings();
        let fonts = TextFonts {
            font: &font,
            fallback: fallback.as_deref(),
            drawings: Some(&drawings),
        };
        let frame = model.emboss_frame(object, part).map_err(fail)?;
        let (scene, _) = model
            .in_scene(bed.as_ref(), whole(args, "copy")?)
            .ok_or("there is no such copy")?;
        let place = frame.then(&scene);
        let mut ends: Vec<f64> = Vec::new();
        let mut line = |a: [f64; 3], b: [f64; 3]| {
            ends.extend(place.apply(a));
            ends.extend(place.apply(b));
        };
        let Some(curve) = curve else {
            let centers = emboss::line_centers(&font, &volume.text);
            let lines = model
                .emboss_lines(object, Some(part), &frame, &centers)
                .map_err(fail)?;
            for points in lines.iter().map(|line| line.points().collect::<Vec<_>>()) {
                for at in 0..points.len() {
                    line(points[at], points[(at + 1) % points.len()]);
                }
            }
            answer["lines"] = json!(ends);
            return Ok(answer);
        };
        let Some(arc) = emboss::text_arc(fonts, &volume.text, &curve).map_err(fail)? else {
            return Ok(answer);
        };
        let mut said = json!({
            "radius": arc.radius_mm,
            "span": arc.angle_deg,
            "too_long": arc.limited_by_length,
            "too_tall": arc.limited_by_height,
        });
        // Off the surface, so that it is not drawn in it.
        const LIFT: f64 = 0.1;
        let lifted = |(p, n): ([f64; 3], [f64; 3])| std::array::from_fn(|i| p[i] + LIFT * n[i]);
        let only = model.is_only_printed_part(object, part).map_err(fail)?;
        let radius = arc.radius_mm;
        let center = [0.0, if arc.inside { radius } else { -radius }];
        let cross = |radius: f64| (0.08 * radius).clamp(1.0, 5.0);
        let around = |count: u32| {
            (0..count).map(move |i| {
                let (sin, cos) =
                    (std::f64::consts::TAU * f64::from(i) / f64::from(count)).sin_cos();
                [center[0] + radius * cos, center[1] + radius * sin]
            })
        };
        if !volume.shape.use_surface || only {
            let flat = |p: [f64; 2]| [p[0], p[1], LIFT / 2.0];
            let ring: Vec<_> = around(180).map(flat).collect();
            for at in 0..ring.len() {
                line(ring[at], ring[(at + 1) % ring.len()]);
            }
            let far = cross(radius);
            let [x, y] = center;
            line(flat([x - far, y]), flat([x + far, y]));
            line(flat([x, y - far]), flat([x, y + far]));
        } else if volume.text.per_glyph {
            let surface = self
                .text_surface(model, object, Some(part), &frame)?
                .ok_or(emboss::NO_SURFACE)?;
            let set = emboss::surface_arc(fonts, &volume.text, &curve, &surface).map_err(fail)?;
            said["surface"] = json!({
                "radius": set.radius_mm,
                "span": set.span_deg,
                "limited": set.limited,
            });
            for at in 0..set.circle.len() {
                let next = set.circle[(at + 1) % set.circle.len()];
                if let (Some(a), Some(b)) = (set.circle[at], next) {
                    line(lifted(a), lifted(b));
                }
            }
            let c: [f64; 3] = lifted((set.center, set.normal));
            let far = cross(set.radius_mm);
            for way in set.axes() {
                line(
                    std::array::from_fn(|i| c[i] - far * way[i]),
                    std::array::from_fn(|i| c[i] + far * way[i]),
                );
            }
        } else {
            let mut points: Vec<[f64; 2]> = around(360).collect();
            points.push(center);
            let mut on = model
                .emboss_projected(object, Some(part), &frame, &points)
                .map_err(fail)?;
            let middle = on.pop().flatten();
            // Not where it jumps to another layer of the object.
            let most = 4.0 * std::f64::consts::TAU * radius / 360.0 + 1.0;
            for at in 0..on.len() {
                if let (Some(a), Some(b)) = (on[at], on[(at + 1) % on.len()]) {
                    let (a, b): ([f64; 3], [f64; 3]) = (lifted(a), lifted(b));
                    let far: f64 = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum();
                    if far.sqrt() <= most {
                        line(a, b);
                    }
                }
            }
            if let Some(middle) = middle {
                let ([x, y, z], far): ([f64; 3], f64) = (lifted(middle), cross(radius));
                line([x - far, y, z], [x + far, y, z]);
                line([x, y - far, z], [x, y + far, z]);
            }
        }
        answer["lines"] = json!(ends);
        answer["curve"] = said;
        Ok(answer)
    }

    /// The text of `config` made for where it stands: on `frame` in
    /// `object` (`part` once it is there), `off` mm off the object
    /// (`create_mesh`, `cut_surface`). Flat, letter by letter, or either cut
    /// from the surface there.
    #[allow(clippy::too_many_arguments)]
    fn text_made(
        &self,
        model: &edge_engine::Model,
        fonts: TextFonts<'_>,
        config: &TextConfiguration,
        curve: Option<&EmbossBend>,
        (depth, kind, use_surface): (f64, PartKind, bool),
        (object, part): (u64, Option<u64>),
        frame: &Transform,
        off: f64,
    ) -> Result<emboss::NewEmboss, String> {
        let fail = |error: edge_engine::Failure| tr(&error.to_string());
        let surface = if use_surface {
            Some(
                self.text_surface(model, object, part, frame)?
                    .ok_or_else(|| tr(emboss::NO_SURFACE))?,
            )
        } else {
            None
        };
        let surface = surface.as_deref();
        // Curved text goes letter by letter only on the surface, never
        // along an outline of the object.
        if let Some(curve) = curve {
            if let (true, Some(surface)) = (config.per_glyph, surface)
                && emboss::text_arc(fonts, config, curve)
                    .map_err(fail)?
                    .is_some()
            {
                return emboss::emboss_on_arc(fonts, config, curve, depth, kind, surface)
                    .map(|(made, _)| made)
                    .map_err(fail);
            }
            return emboss::emboss_bent(fonts, config, Some(curve), depth, kind, surface)
                .map_err(fail);
        }
        if config.per_glyph {
            let centers = emboss::line_centers(fonts.font, config);
            let lines = model
                .emboss_lines(object, part, frame, &centers)
                .map_err(fail)?;
            return emboss::emboss_per_glyph(fonts, config, depth, kind, &lines, off, surface)
                .map_err(fail);
        }
        match surface {
            Some(surface) => emboss::emboss_on_surface(fonts, config, depth, kind, surface),
            None => emboss::emboss(fonts, config, depth, kind),
        }
        .map_err(fail)
    }

    /// The outlines of a text part as it stands in its own frame, and how
    /// many mm one of their units is; refused when its font is not here.
    pub(super) fn outline_of_text(
        &self,
        volume: &edge_engine::TextVolume,
    ) -> Result<(Vec<edge_geom::ExPolygon>, f64), String> {
        let missing = || tr("This part has no outline to export.");
        let at = self.font_list().find(&volume.text).ok_or_else(missing)?;
        let font = self.font(at)?;
        let fallback = self.fallback();
        let drawings = self.drawings();
        let fonts = TextFonts {
            font: &font,
            fallback: fallback.as_deref(),
            drawings: Some(&drawings),
        };
        emboss::text_outline(fonts, volume).map_err(|error| tr(&error.to_string()))
    }

    /// `text_edit`: adds a text (`op` "add") or makes one again (`op`
    /// "set"), one step of the history. With `merge`, a change made again
    /// while the tool stays open on the same text is one step with the
    /// change before it, as one editing of the text.
    fn text_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let op = needed(args, "op")?;
        let style = args.get("style").ok_or("style was not given")?;
        let at = whole(style, "face")? as usize;
        let list = self.font_list();
        let face = list.faces.get(at).ok_or("there is no such font")?.clone();
        let font = self.font(at)?;
        let fallback = self.fallback();
        let drawings = self.drawings();
        let fonts = TextFonts {
            font: &font,
            fallback: fallback.as_deref(),
            drawings: Some(&drawings),
        };
        let depth = style
            .get("depth")
            .and_then(Value::as_f64)
            .ok_or("depth was not given")?
            // `limits.emboss`.
            .clamp(0.01, 1e4);
        let kind = kind_of(text(args, "kind"))?;
        let use_surface = style.get("use_surface").and_then(Value::as_bool) == Some(true);
        let mut model = match &stage.file {
            Some(file) => file.model.clone(),
            None => edge_engine::Model::new(),
        };
        let fail = |error: edge_engine::Failure| tr(&error.to_string());
        let (name, part, made) = match op {
            "add" => {
                let mut config = configuration(style, &face, None)?;
                if let Some(table) = style.get("inline") {
                    config.inline_shapes = self.table_of(&stage, table, &[]);
                }
                let mut text = emboss::emboss(fonts, &config, depth, kind).map_err(fail)?;
                let angle = style
                    .get("angle")
                    .and_then(Value::as_f64)
                    .filter(|angle| *angle != 0.0)
                    .map(|degrees| -degrees.to_radians());
                match args.get("object").and_then(Value::as_u64) {
                    Some(object) => {
                        let copy = whole(args, "copy")?;
                        let hit = match (args.get("origin"), args.get("direction")) {
                            (Some(_), Some(_)) => {
                                let origin = three(args, "origin")?;
                                let direction = three(args, "direction")?;
                                model
                                    .face_hit(bed.as_ref(), copy, origin, direction)
                                    .map_err(|e| e.to_string())?
                                    .map(|hit| (hit.point, hit.normal))
                            }
                            _ => None,
                        };
                        // "Use surface" or "Per glyph" in the style: made
                        // for where the text lands; where it lands nowhere
                        // or the cut gives nothing, flat
                        // (`CreateVolumesJob::process`).
                        if (use_surface || config.per_glyph)
                            && let Some(hit) = hit
                        {
                            let frame = model
                                .emboss_frame_on(bed.as_ref(), copy, hit, angle, None)
                                .map_err(fail)?;
                            let how = (depth, kind, use_surface);
                            let at = (object, None);
                            if let Ok(on) =
                                self.text_made(&model, fonts, &config, None, how, at, &frame, 0.0)
                            {
                                text = on;
                            }
                        }
                        let part = model
                            .add_emboss(bed.as_ref(), object, copy, hit, angle, None, kind, text)
                            .map_err(fail)?;
                        ("Add Emboss text Volume", Some(part), None)
                    }
                    None => {
                        if model.plates().is_empty() {
                            model.add_plate(bed.as_ref()).map_err(fail)?;
                        }
                        let plate = stage
                            .plate
                            .and_then(|id| model.plates().iter().position(|plate| plate.id() == id))
                            .unwrap_or(0);
                        let near = args
                            .get("at")
                            .and_then(Value::as_array)
                            .and_then(|at| Some((at.first()?.as_f64()?, at.get(1)?.as_f64()?)));
                        let copy = model
                            .add_emboss_object(bed.as_ref(), plate, near, angle, text)
                            .map_err(fail)?;
                        let part = model
                            .objects()
                            .last()
                            .and_then(|object| object.shape().part_ids().first().copied());
                        ("Add Emboss text object", part, Some(copy))
                    }
                }
            }
            "set" => {
                let (object, part) = (whole(args, "object")?, whole(args, "part")?);
                let was = model
                    .text_of(object, part)
                    .map_err(fail)?
                    .ok_or("that part is not text")?;
                let mut config = configuration(style, &face, Some(&was.text))?;
                // A style name the page did not change stays.
                config.style_name = was.text.style_name.clone();
                // Nor does the table of drawings a style says nothing of.
                if let Some(table) = style.get("inline") {
                    config.inline_shapes = self.table_of(&stage, table, &was.text.inline_shapes);
                }
                // "Use surface" is not for the object's only printed part
                // (`start_update_volume`, `is_the_only_one_part`).
                let only = model.is_only_printed_part(object, part).map_err(fail)?;
                let use_surface = use_surface && !only;
                // Nor is "Per glyph" (`can_use_per_glyph`).
                config.per_glyph &= !only;
                let mut frame = model.emboss_frame(object, part).map_err(fail)?;
                // A style that says nothing of a curve keeps it.
                let mut curve = match style.get("curve") {
                    Some(_) => curve_of(style)?,
                    None => was.shape.bend,
                };
                let standing = args.get("copy").and_then(Value::as_u64);
                if args.get("curve_on").and_then(Value::as_bool) == Some(true) {
                    // "Curve" ticked: along the edge of a round face under
                    // the text, else by an angle (`draw_curve`).
                    let inside = curve.is_some_and(|curve| curve.inside);
                    let off = match standing {
                        Some(copy) => model
                            .emboss_distance_at(bed.as_ref(), object, part, copy, &frame)
                            .map_err(fail)?
                            .unwrap_or(0.0),
                        None => 0.0,
                    };
                    let ground = if only {
                        emboss::Ground::default()
                    } else {
                        (model.emboss_ground(object, Some(part), &frame, off, use_surface))
                            .map_err(fail)?
                    };
                    let tall = emboss::text_reach(fonts, &config).map_err(fail)?;
                    let radius = ground.circle.zip(tall).map(|((_, radius), [low, high])| {
                        // Inside the face with a margin.
                        let out = if inside { -low } else { high };
                        let margin = (0.05 * radius).clamp(0.5, 2.0);
                        (radius - out.max(0.0) - margin).max(1.0) as f32
                    });
                    let angle = (curve.and_then(|curve| curve.angle))
                        .filter(|angle| *angle > 0.0)
                        .unwrap_or(CURVE_ANGLE);
                    curve = Some(EmbossBend {
                        angle: radius.is_none().then_some(angle),
                        radius,
                        inside,
                        rigid: curve.is_some_and(|curve| curve.rigid),
                    });
                    config.per_glyph = use_surface;
                }
                config.per_glyph &= curve.is_none() || use_surface;
                // "Centre arc on object".
                let centred = args.get("curve_center").and_then(Value::as_bool) == Some(true);
                if let (true, false, Some(curve)) = (centred, only, &curve) {
                    let off = match standing {
                        Some(copy) => model
                            .emboss_distance_at(bed.as_ref(), object, part, copy, &frame)
                            .map_err(fail)?
                            .unwrap_or(0.0),
                        None => 0.0,
                    };
                    let ground = model
                        .emboss_ground(object, Some(part), &frame, off, use_surface)
                        .map_err(fail)?;
                    let arc = emboss::text_arc(fonts, &config, curve).map_err(fail)?;
                    let to = ground.circle.map(|(center, _)| center).or(ground.center);
                    if let (Some(to), Some(arc)) = (to, arc) {
                        let radius = arc.radius_mm;
                        let mut from = [0.0, if arc.inside { radius } else { -radius }];
                        if config.per_glyph
                            && let Some(surface) =
                                self.text_surface(&model, object, Some(part), &frame)?
                        {
                            let set = emboss::surface_arc(fonts, &config, curve, &surface)
                                .map_err(fail)?;
                            from = [set.center[0], set.center[1]];
                        }
                        let by = [to[0] - from[0], to[1] - from[1]];
                        // On a curved surface back onto it along the
                        // text's Z, which stays as it is.
                        let up = if use_surface {
                            (model.emboss_projected(object, Some(part), &frame, &[by]))
                                .map_err(fail)?[0]
                                .map_or(0.0, |(point, _)| point[2])
                        } else {
                            0.0
                        };
                        frame = emboss::moved_in_frame(&frame, [by[0], by[1], up]);
                    }
                }
                // "Mirror", about the text's own middle: what the
                // reference's `GLGizmoEmboss::do_mirror` is for, which
                // nothing there calls (its part menu mirrors the solid as
                // it is, also here).
                let flip = match text(args, "mirror") {
                    Some("x") => Some([-1.0, 1.0]),
                    Some("y") => Some([1.0, -1.0]),
                    Some(other) => return Err(format!("there is no mirroring {other}")),
                    None => None,
                };
                if let Some([x, y]) = flip {
                    let mut mirror = Transform::IDENTITY;
                    (mirror.rows[0][0], mirror.rows[1][1]) = (x, y);
                    frame = mirror.then(&frame);
                }
                // "Rotation" and "From surface": the part turned about and
                // moved along its own Z (`do_local_z_rotate`,
                // `do_local_z_move`).
                if let Some(degrees) = style.get("angle").and_then(Value::as_f64) {
                    // As it stands in the scene, on the copy it was
                    // opened on.
                    let copy = (args.get("copy").and_then(Value::as_u64)).or_else(|| {
                        let of = model.objects().iter().find(|o| o.id() == object)?;
                        Some(of.copies().first()?.id())
                    });
                    let copy = copy.ok_or("there is no such copy")?;
                    let now = model
                        .emboss_angle(bed.as_ref(), copy, &frame)
                        .map_err(fail)?;
                    let wanted = -degrees.to_radians();
                    if (wanted - now).abs() > 1e-9 {
                        frame = model
                            .emboss_turned(bed.as_ref(), copy, &frame, wanted - now)
                            .map_err(fail)?;
                    }
                }
                // "From surface" is not used with "Use surface".
                if let Some(wanted) = style.get("distance").and_then(Value::as_f64)
                    && !use_surface
                    && let Some(copy) = args.get("copy").and_then(Value::as_u64)
                {
                    let now = model
                        .emboss_distance_at(bed.as_ref(), object, part, copy, &frame)
                        .map_err(fail)?
                        .unwrap_or(0.0);
                    if (wanted - now).abs() > 1e-9 {
                        frame = move_along_z(&frame, wanted - now);
                    }
                }
                if let Some(camera) = args.get("face_camera").filter(|v| !v.is_null()) {
                    let copy = whole(args, "copy")?;
                    let eye = camera
                        .get("eye")
                        .map(|_| three(camera, "eye"))
                        .transpose()?;
                    let forward = three(camera, "forward")?;
                    frame = model
                        .emboss_facing(
                            bed.as_ref(),
                            object,
                            copy,
                            &frame,
                            eye,
                            forward,
                            text_keep_up(args),
                        )
                        .map_err(fail)?;
                }
                if use_surface {
                    // Turned on now: the text's origin moved onto the
                    // surface first (`calc_surface_offset`).
                    if !was.shape.use_surface
                        && let Some(offset) = model
                            .emboss_surface_offset(object, part, &frame)
                            .map_err(fail)?
                    {
                        frame = emboss::moved_in_frame(&frame, offset);
                    }
                }
                // Letters set out on the object stand off it by what the
                // panel shows.
                let off = match args.get("copy").and_then(Value::as_u64) {
                    Some(copy) if config.per_glyph && !use_surface => model
                        .emboss_distance_at(bed.as_ref(), object, part, copy, &frame)
                        .map_err(fail)?
                        .unwrap_or(0.0),
                    _ => 0.0,
                };
                let how = (depth, kind, use_surface);
                let at = (object, Some(part));
                let text =
                    self.text_made(&model, fonts, &config, curve.as_ref(), how, at, &frame, off)?;
                let kind = args.get("kind").map(|_| kind);
                model
                    .set_emboss(bed.as_ref(), object, part, text, Some(frame), kind)
                    .map_err(fail)?;
                let name = if flip.is_some() {
                    "Set Mirror"
                } else if centred {
                    "Centre arc on object"
                } else {
                    "Emboss attribute change"
                };
                (name, Some(part), None)
            }
            other => return Err(format!("there is no text edit {other}")),
        };
        let merge = args.get("merge").and_then(Value::as_bool) == Some(true);
        self.embossed(&stage, model, name, merge, part, made)
    }

    /// Puts `model`, changed by the step `name`, in the project's place, a
    /// step of the history of its own or one with the last, and answers as
    /// every edit does, with the part and the copy it made.
    pub(super) fn embossed(
        &self,
        stage: &Stage,
        model: edge_engine::Model,
        name: &'static str,
        merge: bool,
        part: Option<u64>,
        made: Option<u64>,
    ) -> Result<Value, String> {
        let next = Arc::new(File::of(model));
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(stage.id)
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            let project = &mut state.projects[at];
            let still = match (&project.file, &stage.file) {
                (Some(now), Some(then)) => Arc::ptr_eq(now, then),
                (None, None) => true,
                _ => false,
            };
            if !still {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let mut before = project.file.replace(next);
            if merge {
                project.history.amend(name, &mut before);
            }
            push_step(project, name, before, None);
        }
        self.edited(
            stage.id,
            json!({ "done": name, "part": part, "made": made.map(|copy| vec![copy]).unwrap_or_default(), "note": null }),
        )
    }
}

/// Whether "Keep up" is on for "Set text to face camera".
pub(super) fn text_keep_up(args: &Value) -> bool {
    args.get("keep_up").and_then(Value::as_bool) != Some(false)
}

/// The frame moved `by` mm along its own Z, as the panel's "From surface"
/// moves it.
pub(super) fn move_along_z(frame: &Transform, by: f64) -> Transform {
    let z = frame.rows[2];
    let length = (z[0] * z[0] + z[1] * z[1] + z[2] * z[2]).sqrt();
    let mut out = *frame;
    if length > 0.0 {
        for (offset, along) in out.rows[3].iter_mut().zip(z) {
            *offset += by * along / length;
        }
    }
    out
}

pub(super) fn three(args: &Value, key: &str) -> Result<[f64; 3], String> {
    let list: Vec<f64> = args
        .get(key)
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    <[f64; 3]>::try_from(list).map_err(|_| format!("{key} is not three numbers"))
}

#[cfg(test)]
mod tests;
