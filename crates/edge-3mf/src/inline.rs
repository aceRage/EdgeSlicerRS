//! The drawings that stand among a text's letters (InlineShapeTable.hpp,
//! InlineShapes.cpp): each has a character of the private use area in the
//! text, and an entry in the text's table, written as JSON in its
//! `inline_shapes`. A drawing is one of the reference's library, by name,
//! or an SVG of the person's own, which travels as `3D/inline_<hash>.svg`.
//!
//! The table comes from a file and is taken as such: what is not right in
//! it is left out, and every figure is held in its limits.

use std::{collections::HashSet, sync::Arc};

use serde_json::{Map, Value};

/// The characters that stand for drawings (`INLINE_SHAPE_CODE_FIRST`,
/// `INLINE_SHAPE_CODE_LAST`).
pub const INLINE_CODES: std::ops::RangeInclusive<u32> = 0xF700..=0xF8FE;
/// `InlineShapeLimits::max_shapes_per_text`: different drawings of a text.
pub const MAX_INLINE_SHAPES: usize = 32;
/// `InlineShapeLimits::max_placeholders_per_text`: drawings in a text.
pub const MAX_INLINE_USES: usize = 200;
/// The longest table read.
const MAX_JSON: usize = 256 * 1024;
const PREFIX: &str = "3D/inline_";
const SUFFIX: &str = ".svg";

/// Where a drawing comes from (`InlineShapeSource`).
#[derive(Clone, Debug, PartialEq)]
pub enum InlineSource {
    /// One of the library, by the name in [`InlineShape::id`].
    Builtin,
    /// The person's own SVG: the file, none where the project had it
    /// missing, and the entry it was read from or is to be written as.
    Svg {
        data: Option<Arc<Vec<u8>>>,
        path: String,
    },
}

/// What a drawing stands on (`InlineShapeAnchor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InlineAnchor {
    #[default]
    Baseline,
    /// Its middle at half the height of an "x".
    XHeightCenter,
    /// Its middle at half the height of a capital.
    CapCenter,
}

/// One drawing of a text (`InlineShape`).
#[derive(Clone, Debug, PartialEq)]
pub struct InlineShape {
    /// The character that stands for it in the text.
    pub code: u16,
    pub source: InlineSource,
    /// The library's name for it, or the file's.
    pub id: String,
    /// Its height against a capital letter's.
    pub scale: f32,
    /// How far up it is moved, and the room left of it and right of it, in
    /// the font's em.
    pub dy: f32,
    pub gap_l: f32,
    pub gap_r: f32,
    pub flip_x: bool,
    pub anchor: InlineAnchor,
}

impl InlineShape {
    /// A drawing with the reference's usual figures, standing for no
    /// character yet.
    pub fn new(source: InlineSource, id: &str) -> InlineShape {
        InlineShape {
            code: 0,
            source,
            id: id.to_owned(),
            scale: 1.0,
            dy: 0.0,
            gap_l: 0.06,
            gap_r: 0.06,
            flip_x: false,
            anchor: InlineAnchor::default(),
        }
    }

    /// The person's own SVG of the file called `file`.
    pub fn svg(file: &str, data: Arc<Vec<u8>>) -> InlineShape {
        let path = inline_entry_name(&data);
        InlineShape::new(
            InlineSource::Svg {
                data: Some(data),
                path,
            },
            &file_label(file),
        )
    }

    /// The character that stands for it.
    pub fn character(&self) -> Option<char> {
        char::from_u32(u32::from(self.code))
    }

    /// Whether another is drawn the same (`InlineShape::same_content`): it
    /// may stand for a character of its own.
    pub fn same_content(&self, other: &InlineShape) -> bool {
        let source = match (&self.source, &other.source) {
            (InlineSource::Svg { data: a, .. }, InlineSource::Svg { data: b, .. }) => a == b,
            (InlineSource::Builtin, InlineSource::Builtin) => self.id == other.id,
            _ => false,
        };
        source
            && InlineShape {
                code: self.code,
                source: self.source.clone(),
                id: self.id.clone(),
                ..other.clone()
            } == *self
    }
}

/// Puts a drawing in a text's table and answers with the character that
/// stands for it: the one of the same drawing already there, else the first
/// that is free and that the font (`taken`) does not draw itself. None when
/// the table is full (`add_inline_shape`).
pub fn add_inline(
    table: &mut Vec<InlineShape>,
    mut shape: InlineShape,
    taken: impl Fn(char) -> bool,
) -> Option<char> {
    if let Some(same) = table.iter().find(|held| held.same_content(&shape)) {
        return same.character();
    }
    if table.len() >= MAX_INLINE_SHAPES {
        return None;
    }
    let free = INLINE_CODES
        .filter_map(char::from_u32)
        .find(|ch| !taken(*ch) && !table.iter().any(|held| held.character() == Some(*ch)))?;
    shape.code = u32::from(free) as u16;
    table.push(shape);
    Some(free)
}

/// Whether a character is one that may stand for a drawing.
pub fn is_inline_code(ch: char) -> bool {
    INLINE_CODES.contains(&u32::from(ch))
}

/// The text with each drawing named, "[star]", as a part's name shows it
/// (`text_volume_name`): new lines as spaces, characters that stand for
/// nothing left out.
pub fn inline_text_name(text: &str, table: &[InlineShape]) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' | '\r' => out.push(' '),
            _ if !is_inline_code(ch) => out.push(ch),
            _ => {
                let Some(shape) = table.iter().find(|held| held.character() == Some(ch)) else {
                    continue;
                };
                let name = clean(&shape.id, 40);
                out.push('[');
                out.push_str(if name.is_empty() { "shape" } else { &name });
                out.push(']');
            }
        }
    }
    out
}

/// A name without what would confuse where it is shown (`clean_shape_name`).
fn clean(name: &str, most: usize) -> String {
    name.chars()
        .filter(|c| {
            !(c.is_ascii_control() || matches!(c, '[' | ']' | '\u{fffd}') || is_inline_code(*c))
        })
        .take(most)
        .collect()
}

/// A drawing's name of its file's (`inline_svg_display_name`).
fn file_label(file: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.rfind('.').map_or(name, |dot| &name[..dot]);
    let name = clean(name, 40);
    match name.trim_matches(' ') {
        "" => "svg".to_owned(),
        name => name.to_owned(),
    }
}

/// The entry a drawing is written as, of what is in it
/// (`inline_svg_entry_name`).
pub fn inline_entry_name(data: &[u8]) -> String {
    let hash = data.iter().fold(1_469_598_103_934_665_603_u64, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(1_099_511_628_211)
    });
    format!("{PREFIX}{:08x}{SUFFIX}", (hash ^ (hash >> 32)) as u32)
}

/// Whether an entry's name is one a drawing may have
/// (`is_inline_svg_entry_name`): nothing that leaves its folder.
pub(crate) fn is_entry_name(name: &str) -> bool {
    let Some(own) = name
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(SUFFIX))
    else {
        return false;
    };
    (1..=64).contains(&own.len())
        && own
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The table as the file holds it (`inline_shapes_to_json`): figures that
/// are the usual ones left out, the others to four decimals.
pub fn inline_to_json(table: &[InlineShape]) -> String {
    let usual = InlineShape::new(InlineSource::Builtin, "");
    let entries: Vec<Value> = table
        .iter()
        .map(|shape| {
            // In the order of their names, as the reference writes them.
            let mut entry = Map::new();
            let round = |value: f32| Value::from((f64::from(value) * 1e4).round() / 1e4);
            if shape.anchor != usual.anchor {
                entry.insert("a".into(), Value::from(shape.anchor as u8));
            }
            entry.insert("c".into(), Value::from(shape.code));
            if shape.dy != usual.dy {
                entry.insert("dy".into(), round(shape.dy));
            }
            if let InlineSource::Svg { path, .. } = &shape.source {
                entry.insert("f".into(), Value::from(path.as_str()));
            }
            if shape.flip_x {
                entry.insert("fx".into(), Value::from(true));
            }
            if shape.gap_l != usual.gap_l {
                entry.insert("gl".into(), round(shape.gap_l));
            }
            if shape.gap_r != usual.gap_r {
                entry.insert("gr".into(), round(shape.gap_r));
            }
            entry.insert("id".into(), Value::from(shape.id.as_str()));
            let kind = match shape.source {
                InlineSource::Builtin => "b",
                InlineSource::Svg { .. } => "f",
            };
            entry.insert("k".into(), Value::from(kind));
            if shape.scale != usual.scale {
                entry.insert("s".into(), round(shape.scale));
            }
            Value::Object(entry)
        })
        .collect();
    Value::from(entries).to_string()
}

/// Reads a table (`inline_shapes_from_json`), without the SVGs' own data:
/// an entry that is not right is left out, one text's 32 at most kept.
pub fn inline_from_json(json: &str) -> Vec<InlineShape> {
    if json.len() > MAX_JSON {
        return Vec::new();
    }
    let Ok(Value::Array(entries)) = serde_json::from_str(json) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| read_entry(entry, &mut seen))
        .take(MAX_INLINE_SHAPES)
        .collect()
}

fn read_entry(entry: &Value, seen: &mut HashSet<u32>) -> Option<InlineShape> {
    let code = u32::try_from(entry.get("c")?.as_i64()?).ok()?;
    let kind = entry.get("k")?.as_str()?;
    if !INLINE_CODES.contains(&code) || !seen.insert(code) {
        return None;
    }
    let id = clean(
        entry.get("id").and_then(Value::as_str).unwrap_or_default(),
        64,
    );
    let source = match kind {
        "b" if !id.is_empty() => InlineSource::Builtin,
        "f" => {
            let path = entry.get("f")?.as_str()?;
            is_entry_name(path).then(|| InlineSource::Svg {
                data: None,
                path: path.to_owned(),
            })?
        }
        _ => return None,
    };
    let mut shape = InlineShape::new(source, &id);
    shape.code = code as u16;
    let held = |key: &str, usual: f32, low: f64, high: f64| {
        let value = entry.get(key).and_then(Value::as_f64);
        value.map_or(usual, |value| value.clamp(low, high) as f32)
    };
    shape.scale = held("s", shape.scale, 0.05, 20.0);
    shape.dy = held("dy", shape.dy, -5.0, 5.0);
    shape.gap_l = held("gl", shape.gap_l, -0.5, 2.0);
    shape.gap_r = held("gr", shape.gap_r, -0.5, 2.0);
    shape.flip_x = entry.get("fx").and_then(Value::as_bool) == Some(true);
    shape.anchor = match entry.get("a").and_then(Value::as_i64) {
        Some(1) => InlineAnchor::XHeightCenter,
        Some(2) => InlineAnchor::CapCenter,
        _ => InlineAnchor::Baseline,
    };
    Some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_reads_back_as_written_and_is_the_references_text() {
        let mut table = Vec::new();
        let mut dot = InlineShape::new(InlineSource::Builtin, "dot");
        (dot.scale, dot.anchor) = (0.36, InlineAnchor::XHeightCenter);
        let logo = InlineShape::svg("/a/My [logo].svg", Arc::new(b"<svg/>".to_vec()));
        // The font draws the second character itself.
        let taken = |ch: char| ch == '\u{f701}';
        assert_eq!(add_inline(&mut table, dot.clone(), taken), Some('\u{f700}'));
        assert_eq!(
            add_inline(&mut table, logo.clone(), taken),
            Some('\u{f702}')
        );
        assert_eq!(add_inline(&mut table, dot, taken), Some('\u{f700}'));
        let json = inline_to_json(&table);
        let name = inline_entry_name(b"<svg/>");
        assert_eq!(
            json,
            format!(
                r#"[{{"a":1,"c":63232,"id":"dot","k":"b","s":0.36}},{{"c":63234,"f":"{name}","id":"My logo","k":"f"}}]"#
            )
        );
        let back = inline_from_json(&json);
        assert_eq!(back[0], table[0]);
        assert_eq!((back[1].code, back[1].id.as_str()), (0xF702, "My logo"));
        assert_eq!(
            inline_text_name("a\u{f700}\nb\u{f702}\u{f703}", &table),
            "a[dot] b[My logo]"
        );
        for _ in 0..MAX_INLINE_SHAPES - 2 {
            let mut next = InlineShape::new(InlineSource::Builtin, "star");
            next.dy = table.len() as f32 / 10.0;
            assert!(add_inline(&mut table, next, taken).is_some());
        }
        let last = InlineShape::new(InlineSource::Builtin, "one more");
        assert_eq!(add_inline(&mut table, last, taken), None);
    }

    #[test]
    fn what_is_not_right_in_a_table_is_left_out() {
        let read = inline_from_json(
            r#"[3, {"c":63232,"k":"b","id":"a","s":1e9,"gl":-7,"a":9,"fx":1},
                {"c":63232,"k":"b","id":"twice"}, {"c":65,"k":"b","id":"letter"},
                {"c":63233,"k":"b","id":"[]"}, {"c":63234,"k":"f","id":"x","f":"3D/../x.svg"},
                {"c":63235,"k":"f","id":"y","f":"3D/inline_ab.svg","dy":"up"},
                {"c":1.5,"k":"b","id":"b"}, {"c":63236,"k":"z","id":"z"}]"#,
        );
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].scale, read[0].gap_l), (20.0, -0.5));
        assert_eq!(read[0].anchor, InlineAnchor::Baseline);
        assert!(!read[0].flip_x);
        assert_eq!(read[1].dy, 0.0);
        for bad in ["", "{", "{}", "null"] {
            assert!(inline_from_json(bad).is_empty());
        }
        assert!(!is_entry_name("3D/inline_.svg") && !is_entry_name("3D/inline_a/b.svg"));
        assert!(!is_entry_name(&format!("3D/inline_{}.svg", "a".repeat(65))));
    }
}
