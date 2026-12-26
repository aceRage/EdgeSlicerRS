//! "Insert": shapes, symbols and SVGs put among the letters of a text
//! (Gizmos/EmbossInsert.cpp, libslic3r/InlineShapes.cpp).
//!
//! The page keeps a text's table of drawings as the project's file has it
//! (`style.inline`): each drawing with the character that stands for it.
//! An SVG of the person's own is told by the name its file has in the
//! project, which is made of what is in it; the file itself stays here.

use std::{io::Read as _, sync::Arc};

use edge_engine::{
    InlineAnchor, InlineShape, InlineSource, MAX_INLINE_SHAPES, MAX_INLINE_USES, TextConfiguration,
    add_inline,
    emboss::{self, DrawingAnchor, DrawingLibrary, SvgError, TextFonts, UnitBox},
    inline_entry_name, inline_from_json, inline_to_json, is_inline_code,
};
use edge_text::{Font, Glyph};
use serde_json::{Value, json};

use super::{Stage, path_data};
use crate::api::{
    Session,
    i18n::{fill, tr},
    lock, needed, text, whole,
};

/// UntrustedInput.hpp `SVG_SIZE_LIMIT`.
const MAX_BYTES: u64 = 8 << 20;

/// FontFallback.cpp `symbol_picker_groups`: characters the bundled symbol
/// font draws, under the names of EmbossInsert.cpp `symbol_group_titles`.
#[rustfmt::skip]
const SYMBOLS: [(&str, &[u32]); 8] = [
    ("Bullets and marks", &[0x2022, 0x2713, 0x2714, 0x2715, 0x2716, 0x2717, 0x2718]),
    ("Stars", &[0x2605, 0x2606, 0x2726, 0x2727, 0x2729, 0x272A, 0x272B, 0x272C, 0x272D, 0x272E, 0x272F, 0x2730, 0x2736, 0x2737, 0x2738, 0x2739, 0x273A, 0x273B, 0x2742, 0x2B50, 0x2B51, 0x2B52]),
    ("Hearts and cards", &[0x2660, 0x2661, 0x2662, 0x2663, 0x2664, 0x2665, 0x2666, 0x2667, 0x2764, 0x2763, 0x2765]),
    ("Geometric", &[0x25A0, 0x25A1, 0x25AA, 0x25AB, 0x25B2, 0x25B3, 0x25B6, 0x25B7, 0x25BC, 0x25BD, 0x25C0, 0x25C1, 0x25C6, 0x25C7, 0x25CB, 0x25CF, 0x25D0, 0x25D1, 0x25D2, 0x25D3, 0x25EF, 0x25A3, 0x25C9, 0x25CE]),
    ("Arrows", &[0x2B05, 0x2B06, 0x2B07, 0x2B0C, 0x2B0D, 0x27A4, 0x2794, 0x279C, 0x27A1, 0x279E, 0x27B2, 0x2799, 0x27A2, 0x27BE]),
    ("Weather and nature", &[0x2600, 0x2601, 0x2602, 0x2603, 0x2604, 0x2614, 0x2618, 0x2744, 0x2745, 0x2746, 0x2740, 0x2741, 0x273F, 0x2743, 0x26A1, 0x2B1B, 0x26C4, 0x26C5]),
    ("Objects", &[0x2702, 0x2706, 0x2708, 0x2709, 0x270C, 0x270D, 0x270E, 0x270F, 0x2615, 0x260E, 0x26BD, 0x26BE, 0x267F, 0x26CF]),
    ("Signs", &[0x2620, 0x2622, 0x2623, 0x26A0, 0x26D4, 0x2680, 0x2681, 0x2682, 0x2683, 0x2684, 0x2685, 0x2668]),
];

/// One of the person's own drawings: its name, and its file.
pub(super) type Own = (String, Arc<Vec<u8>>);

/// `shape_category_title`.
fn category(name: &str) -> String {
    match name {
        "geometric" => tr("Geometric"),
        "marks" => tr("Marks"),
        "arrows" => tr("Arrows"),
        "nature" => tr("Nature"),
        "symbols" => tr("Symbols"),
        "objects" => tr("Objects"),
        "" => tr("Shapes"),
        other => other.to_owned(),
    }
}

/// A text's table for the page, each of the person's own by the name of
/// what is in it.
pub(super) fn shown(config: &TextConfiguration) -> Value {
    let mut table = config.inline_shapes.clone();
    for shape in &mut table {
        if let InlineSource::Svg {
            data: Some(data),
            path,
        } = &mut shape.source
        {
            *path = inline_entry_name(data);
        }
    }
    serde_json::from_str(&inline_to_json(&table)).unwrap_or_else(|_| json!([]))
}

/// The drawings and the characters that stand for them which a text shows
/// nothing for: missing from the project, or from the library here.
pub(super) fn lost(config: &TextConfiguration, library: &DrawingLibrary) -> usize {
    let drawn = |ch: char| {
        let shape = config
            .inline_shapes
            .iter()
            .find(|shape| shape.character() == Some(ch));
        shape.is_some_and(|shape| match &shape.source {
            InlineSource::Builtin => library.unit(&shape.id).is_some(),
            InlineSource::Svg { data, .. } => data
                .as_ref()
                .is_some_and(|data| library.own(data).is_some()),
        })
    };
    let marks = config.text.chars().filter(|ch| is_inline_code(*ch));
    marks.filter(|ch| !drawn(*ch)).count()
}

/// The library's drawing as it is put into a text (`make_entry`).
fn entry(library: &DrawingLibrary, id: &str) -> Option<InlineShape> {
    let place = library.find(id)?.place;
    let mut shape = InlineShape::new(InlineSource::Builtin, id);
    shape.scale = place.scale;
    (shape.gap_l, shape.gap_r) = (place.gap_l, place.gap_r);
    shape.flip_x = place.flip_x;
    shape.anchor = match place.anchor {
        DrawingAnchor::Baseline => InlineAnchor::Baseline,
        DrawingAnchor::XHeightCenter => InlineAnchor::XHeightCenter,
        DrawingAnchor::CapCenter => InlineAnchor::CapCenter,
    };
    Some(shape)
}

/// The SVG a call names, by its `path` or its text (`data`) and `name`
/// (`load_user_inline_svg`).
fn read(what: &Value) -> Result<InlineShape, String> {
    let (name, data) = match text(what, "data") {
        Some(data) => (
            text(what, "name").unwrap_or_default(),
            Some(data.as_bytes().to_vec()),
        ),
        None => {
            let path = needed(what, "path")?;
            let mut data = Vec::new();
            let read = std::fs::File::open(path)
                .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut data));
            (path, read.is_ok().then_some(data))
        }
    };
    let file = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let refused = |why: String| {
        fill(
            &tr("The SVG file cannot be inserted into the text (%1%): %2%."),
            &[&file, &why],
        )
    };
    let data = data.ok_or_else(|| refused("the file cannot be read".into()))?;
    match emboss::drawing_unit(&data, UnitBox::Ink) {
        Ok(_) => Ok(InlineShape::svg(file, Arc::new(data))),
        Err(SvgError::TooLarge) => Err(fill(
            &tr("The SVG file is too large to be inserted into the text (limit %1% MB) (%2%)."),
            &[&(MAX_BYTES >> 20), &file],
        )),
        Err(why) => Err(refused(why.to_string())),
    }
}

impl Session {
    /// The library of drawings, read when first asked for.
    pub(super) fn drawings(&self) -> Arc<DrawingLibrary> {
        if let Some(library) = lock(&self.fonts).drawings.clone() {
            return library;
        }
        let dir = self.resources_dir().map(|dir| dir.join("shapes/inline"));
        let library = Arc::new(
            dir.map(|dir| DrawingLibrary::open(&dir))
                .unwrap_or_default(),
        );
        lock(&self.fonts).drawings = Some(library.clone());
        library
    }

    /// Every SVG of the project's texts and those chosen since the program
    /// was started, each once (`collect_user_svgs`).
    fn own_drawings(&self, stage: &Stage) -> Vec<Own> {
        let mut found: Vec<Own> = Vec::new();
        let mut add = |name: &str, data: &Arc<Vec<u8>>| {
            if !found.iter().any(|(_, held)| held == data) {
                found.push((name.to_owned(), data.clone()));
            }
        };
        let objects = stage.file.iter().flat_map(|file| file.model.objects());
        for part in objects.flat_map(|object| object.shape().parts()) {
            for shape in part.text.iter().flat_map(|text| &text.text.inline_shapes) {
                if let InlineSource::Svg {
                    data: Some(data), ..
                } = &shape.source
                {
                    add(&shape.id, data);
                }
            }
        }
        for (name, data) in &lock(&self.fonts).own {
            add(name, data);
        }
        found
    }

    /// The page's table with the files of the person's own drawings: of the
    /// text as it was (`kept`), of the project, or chosen since.
    pub(super) fn table_of(
        &self,
        stage: &Stage,
        table: &Value,
        kept: &[InlineShape],
    ) -> Vec<InlineShape> {
        let mut table = inline_from_json(&table.to_string());
        let wants = |shape: &InlineShape| matches!(shape.source, InlineSource::Svg { .. });
        if !table.iter().any(wants) {
            return table;
        }
        let all = self.own_drawings(stage);
        for shape in &mut table {
            if let InlineSource::Svg { data, path } = &mut shape.source {
                let own = kept.iter().find_map(|shape| match &shape.source {
                    InlineSource::Svg {
                        data: Some(data), ..
                    } if inline_entry_name(data) == *path => Some(data),
                    _ => None,
                });
                let any = || {
                    let mut all = all.iter().map(|(_, data)| data);
                    all.find(|data| inline_entry_name(data) == *path)
                };
                *data = own.or_else(any).cloned();
            }
        }
        table
    }

    /// `text_shapes`: what "Insert" offers for a text in the font `face`:
    /// the library, the symbols, and the person's own drawings.
    pub(super) fn text_shapes(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let library = self.drawings();
        let drawn = |unit: Option<Arc<emboss::DrawingUnit>>| {
            unit.map_or((String::new(), [0.0; 4]), |unit| {
                path_data(&unit.shape, 1e-4)
            })
        };
        let shapes: Vec<Value> = (library.shapes().iter())
            .map(|info| {
                let (d, view) = drawn(library.unit(&info.id));
                json!({
                    "id": info.id, "name": info.name, "category": category(&info.category),
                    "d": d, "box": view,
                })
            })
            .collect();
        let font = self.font(whole(args, "face")? as usize)?;
        let mut symbols = Vec::new();
        if let Some(from) = self.fallback() {
            let of = |font: &Font, ch: char| -> Option<Glyph> {
                edge_text::raw_glyph(font, ch, 0.5).ok().flatten()
            };
            // On one em, so that a bullet stays small beside a star.
            let scale = 1e-1 / f64::from(from.units_per_em.max(1));
            for (title, codes) in SYMBOLS {
                let marks: Vec<Value> = (codes.iter())
                    .filter_map(|code| char::from_u32(*code))
                    .filter_map(|ch| {
                        let (d, view) = path_data(&of(&from, ch)?.shape, scale);
                        Some(json!({
                            "ch": ch, "code": format!("U+{:04X}", u32::from(ch)),
                            "d": d, "box": view, "lacking": !font.covers(ch),
                        }))
                    })
                    .collect();
                symbols.push(json!({ "title": tr(title), "marks": marks }));
            }
        }
        let own: Vec<Value> = (self.own_drawings(&stage).iter())
            .map(|(name, data)| {
                let (d, view) = drawn(library.own(data));
                json!({ "name": name, "key": inline_entry_name(data), "d": d, "box": view })
            })
            .collect();
        Ok(json!({ "shapes": shapes, "symbols": symbols, "own": own }))
    }

    /// `text_insert`: puts a drawing in a text's table (`inline`): the
    /// library's `id`, one of the person's own by its `key`, or one from a
    /// file. Answers with the table and the character that stands for it in
    /// the text, which the page puts where the caret is (`insert_shape`).
    pub(super) fn text_insert(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let font = self.font(whole(args, "face")? as usize)?;
        let table = args.get("inline").cloned().unwrap_or_else(|| json!([]));
        let mut table = self.table_of(&stage, &table, &[]);
        let uses = text(args, "text").unwrap_or_default().chars();
        if uses.filter(|ch| is_inline_code(*ch)).count() >= MAX_INLINE_USES {
            return Err(fill(
                &tr("A text can hold at most %1% shapes."),
                &[&MAX_INLINE_USES],
            ));
        }
        let what = args.get("what").ok_or("what was not given")?;
        let shape = if let Some(id) = text(what, "id") {
            entry(&self.drawings(), id).ok_or("there is no such shape")?
        } else if let Some(key) = text(what, "key") {
            let all = self.own_drawings(&stage);
            let (name, data) = (all.into_iter())
                .find(|(_, data)| inline_entry_name(data) == key)
                .ok_or("there is no such drawing")?;
            InlineShape::svg(&format!("{name}.svg"), data)
        } else {
            let shape = read(what)?;
            if let InlineSource::Svg {
                data: Some(data), ..
            } = &shape.source
            {
                let own = &mut lock(&self.fonts).own;
                if !own.iter().any(|(_, held)| held == data) {
                    own.push((shape.id.clone(), data.clone()));
                }
            }
            shape
        };
        let ch = add_inline(&mut table, shape, |ch| font.covers(ch)).ok_or_else(|| {
            fill(
                &tr("A text can use at most %1% different shapes."),
                &[&MAX_INLINE_SHAPES],
            )
        })?;
        let table: Value =
            serde_json::from_str(&inline_to_json(&table)).map_err(|e| e.to_string())?;
        Ok(json!({ "ch": ch, "inline": table }))
    }

    /// `text_box_font`: the drawings of the table `inline` as a font for the
    /// box the text is typed in, beside the font `face`; its bytes in hex.
    pub(super) fn text_box_font(&self, args: &Value) -> Result<Value, String> {
        use std::fmt::Write as _;
        let stage = self.stage_of(args)?;
        let font = self.font(whole(args, "face")? as usize)?;
        let table = args.get("inline").cloned().unwrap_or_else(|| json!([]));
        let config = TextConfiguration {
            inline_shapes: self.table_of(&stage, &table, &[]),
            size_in_mm: 10.0,
            ..TextConfiguration::default()
        };
        let library = self.drawings();
        let fonts = TextFonts {
            font: &font,
            fallback: None,
            drawings: Some(&library),
        };
        let data = emboss::drawings_font(fonts, &config).map_err(|e| e.to_string())?;
        let mut hex = String::with_capacity(2 * data.len());
        for byte in data {
            let _ = write!(hex, "{byte:02x}");
        }
        Ok(json!({ "font": hex }))
    }
}
