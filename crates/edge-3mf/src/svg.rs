//! Embossed pictures in a project file: a part whose `<slic3rpe:shape
//! .../>` names an SVG (`filepath3mf`), and the drawing itself, an entry
//! `3D/<name>.svg` (bbs_3mf.cpp `_extract_embossed_svg_shape_file`,
//! `to_xml(EmbossShape::SvgFile)`; Model.hpp `ModelVolume::is_svg`).

use std::{collections::HashMap, sync::Arc};

use edge_mesh::Mesh;

use crate::{
    EmbossShape, Object, Project, TextConfiguration, TextVolume,
    inline::{InlineShape, InlineSource, inline_entry_name, is_entry_name},
    kept::{Entry, KeptFile},
};

/// The largest drawing read (UntrustedInput.hpp `SVG_MAX_FILE_BYTES`).
const MAX_BYTES: usize = 8 << 20;
const DIR: &str = "3D/";

/// A part made of an SVG drawing: how it was raised, and the drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgVolume {
    /// With `svg_path`, the file on the disk the drawing is from, and
    /// `svg_path_in_3mf`, its entry's name once it has one.
    pub shape: EmbossShape,
    pub data: Arc<Vec<u8>>,
}

/// The parts' drawings to write: each part's entry's name, by the
/// object's and the part's place, and the entries.
#[derive(Default)]
pub(crate) struct Files {
    pub names: HashMap<(usize, usize), String>,
    pub entries: Vec<(String, Arc<Vec<u8>>)>,
    /// The texts whose drawings go under other names than they had, as
    /// they are to be described.
    pub texts: HashMap<(usize, usize), TextConfiguration>,
}

/// Gives each part the drawing its shape names, taking the entry off those
/// kept as they were. A part whose drawing is missing or too large stays as
/// the file describes it, and can only not be changed.
pub(crate) fn attach(objects: &mut [Object], files: &mut Vec<KeptFile>) {
    let mut used: Vec<String> = Vec::new();
    for part in objects.iter_mut().flat_map(|object| &mut object.parts) {
        let Some(own) = &mut part.kept else { continue };
        if let Some(text) = &mut part.text {
            attach_inline(text, files, &mut used);
            if let Some(read) = &mut Arc::make_mut(own).read {
                read.text = Some(text.clone());
            }
            continue;
        }
        let Some(shape) = EmbossShape::from_entries(&own.entries) else {
            continue;
        };
        let Some(name) = &shape.svg_path_in_3mf else {
            continue;
        };
        let Some(file) = files.iter().find(|file| file.name == *name) else {
            continue;
        };
        if file.bytes.len() > MAX_BYTES || !is_entry(name) {
            continue;
        }
        used.push(name.clone());
        let svg = Arc::new(SvgVolume {
            data: file.bytes.clone(),
            shape,
        });
        if let Some(read) = &mut Arc::make_mut(own).read {
            read.svg = Some(svg.clone());
        }
        part.svg = Some(svg);
    }
    files.retain(|file| !used.contains(&file.name));
}

/// Gives a text's own drawings their files. One that is missing stays
/// without, and is not drawn.
fn attach_inline(text: &mut Arc<TextVolume>, files: &[KeptFile], used: &mut Vec<String>) {
    let wants = |shape: &InlineShape| matches!(shape.source, InlineSource::Svg { data: None, .. });
    if !text.text.inline_shapes.iter().any(wants) {
        return;
    }
    for shape in &mut Arc::make_mut(text).text.inline_shapes {
        if let InlineSource::Svg { data, path } = &mut shape.source
            && let Some(file) = files.iter().find(|file| file.name == *path)
            && file.bytes.len() <= MAX_BYTES
        {
            *data = Some(file.bytes.clone());
            used.push(path.clone());
        }
    }
}

/// Whether an entry's name is one the reference looks for a drawing under
/// (`_is_svg_shape_file`).
fn is_entry(name: &str) -> bool {
    name.starts_with(DIR) && name.ends_with(".svg")
}

/// Names the project's drawings. One keeps the name it was read under;
/// a new one gets its file's (`create_unique_3mf_filepath`); parts of the
/// same drawing share an entry.
///
/// Not as the reference: it writes an entry for each part, so that copies
/// of a part leave the same name in the package twice; and two different
/// drawings under one name (parts brought from two projects) are told
/// apart here.
pub(crate) fn files(project: &Project, taken: &[String]) -> Files {
    let mut out = Files::default();
    let parts = || {
        project.objects.iter().enumerate().flat_map(|(at, object)| {
            (object.parts.iter().enumerate())
                .filter_map(move |(index, part)| Some(((at, index), part.svg.as_deref()?)))
        })
    };
    for named in [true, false] {
        for (at, svg) in parts() {
            let wanted = svg.shape.svg_path_in_3mf.as_deref();
            let wanted = wanted.filter(|name| is_entry(name) && is_plain(name));
            if wanted.is_some() != named {
                continue;
            }
            let base = match wanted {
                Some(name) => name[DIR.len()..name.len() - 4].to_owned(),
                None => stem(svg.shape.svg_path.as_deref().unwrap_or_default()),
            };
            let name = out.placed(&base, &svg.data, taken);
            out.names.insert(at, name);
        }
    }
    // The drawings within texts, named by what is in them.
    for (at, object) in project.objects.iter().enumerate() {
        for (index, part) in object.parts.iter().enumerate() {
            let Some(text) = &part.text else { continue };
            let mut config = text.text.clone();
            for shape in &mut config.inline_shapes {
                let InlineSource::Svg {
                    data: Some(data),
                    path,
                } = &mut shape.source
                else {
                    continue;
                };
                if !is_entry_name(path) {
                    *path = inline_entry_name(data);
                }
                let base = path[DIR.len()..path.len() - 4].to_owned();
                *path = out.placed(&base, data, taken);
            }
            if config.inline_shapes != text.text.inline_shapes {
                out.texts.insert((at, index), config);
            }
        }
    }
    out
}

impl Files {
    /// The entry `data` is written as: `base`, numbered while another
    /// drawing has that name.
    fn placed(&mut self, base: &str, data: &Arc<Vec<u8>>, taken: &[String]) -> String {
        let mut number = 1;
        loop {
            let name = match number {
                1 => format!("{DIR}{base}.svg"),
                _ => format!("{DIR}{base}_{number}.svg"),
            };
            number += 1;
            let same = |other: &str| other.eq_ignore_ascii_case(&name);
            if let Some((other, held)) = self.entries.iter().find(|(other, _)| same(other)) {
                if held == data {
                    return other.clone();
                }
            } else if !taken.iter().any(|other| same(other)) {
                self.entries.push((name.clone(), data.clone()));
                return name;
            }
        }
    }
}

/// Describes a text again whose drawings go under other names.
pub(crate) fn rename(entries: &mut [Entry], text: &TextConfiguration) {
    for entry in entries {
        if let Entry::Raw(raw) = entry
            && raw.starts_with("<slic3rpe:text")
        {
            *raw = text.written();
        }
    }
}

/// Whether a name stays inside the package ([`crate::kept::role`]).
fn is_plain(name: &str) -> bool {
    !name.contains(['\\', ':']) && !name.split('/').any(|part| matches!(part, "" | "." | ".."))
}

/// A drawing's name of the path of its file, on any system, without what
/// an entry's name must not have; "unknown" for none.
fn stem(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = match file.len().checked_sub(4).and_then(|at| file.get(at..)) {
        Some(end) if end.eq_ignore_ascii_case(".svg") => &file[..file.len() - 4],
        _ => file,
    };
    let stem: String = stem
        .chars()
        .map(|c| if c == ':' || c.is_control() { '_' } else { c })
        .collect();
    // "3D/inline_*.svg" are the drawings within a text.
    if stem.trim_matches(['.', ' ']).is_empty() || stem.starts_with("inline_") {
        return format!("unknown{stem}")
            .trim_end_matches(['.', ' '])
            .to_owned();
    }
    stem
}

/// Describes a part's drawing, or its being none any more, among its
/// entries: as it was read while it is that and its entry has its name.
pub(crate) fn describe(
    entries: &mut Vec<Entry>,
    read: Option<&Arc<SvgVolume>>,
    now: Option<&Arc<SvgVolume>>,
    name: Option<&str>,
    mesh: &Mesh,
) {
    let same = match (read, now) {
        (Some(read), Some(now)) => {
            Arc::ptr_eq(read, now) && read.shape.svg_path_in_3mf.as_deref() == name
        }
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    entries.retain(|entry| !crate::kept::is_text_or_shape(entry));
    let Some(svg) = now else { return };
    let shape = EmbossShape {
        svg_path_in_3mf: name.map(str::to_owned),
        ..svg.shape.clone()
    };
    let centre = mesh.bounds().map_or([0.0; 3], |(low, high)| {
        std::array::from_fn(|axis| (f64::from(low[axis]) + f64::from(high[axis])) / 2.0)
    });
    let at = entries
        .iter()
        .rposition(|entry| matches!(entry, Entry::Meta { .. }))
        .map_or(0, |at| at + 1);
    entries.insert(at, Entry::Raw(shape.written(centre)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_of_the_file_and_stay_in_the_package() {
        assert_eq!(stem("/a/b/star.SVG"), "star");
        assert_eq!(stem(r"C:\pictures\a b.svg"), "a b");
        assert_eq!(stem(""), "unknown");
        assert_eq!(stem("/a/...svg"), "unknown");
        assert_eq!(stem("é"), "é");
        assert_eq!(stem("inline_1.svg"), "unknowninline_1");
        assert!(is_plain("3D/a.svg"));
        assert!(!is_plain("3D/../a.svg") && !is_plain("3D//a.svg"));
    }
}
