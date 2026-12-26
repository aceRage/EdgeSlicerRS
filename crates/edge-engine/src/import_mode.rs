//! What the objects of a project keep when they are brought into another
//! one (CustomModels.cpp `apply_project_import_mode`): their geometry only,
//! or the settings set on them too, made fit for where they come to.

use std::cell::Cell;
use std::sync::Arc;

use super::{Model, Shape};

/// What was changed of the settings that came along
/// (`custom_models::ImportReport`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MadeFit {
    /// How many settings a file from elsewhere may not set were taken out.
    pub removed: usize,
    /// The highest filament asked for, when there are not that many.
    pub missing: Option<usize>,
}

/// Whether a setting runs a program, writes outside the folder a file is
/// saved in or goes to another machine, which a file from elsewhere may not
/// set (UntrustedInput.cpp `find_untrusted_settings`).
pub(super) fn untrusted(key: &str, value: &str) -> bool {
    let empty = |c: char| c.is_whitespace() || matches!(c, '"' | ';' | ',');
    let value = value.trim_matches(empty);
    if value.is_empty() {
        return false;
    }
    match key {
        "post_process"
        | "slicing_pipeline_plugin"
        | "print_plugin_config_overrides"
        | "printer_plugin_config_overrides"
        | "filament_plugin_config_overrides"
        | "print_host"
        | "print_host_webui"
        | "printhost_apikey"
        | "printhost_cafile"
        | "printhost_user"
        | "printhost_password"
        | "printhost_port" => true,
        "filename_format" => leaves_folder(value),
        // On a share or behind an address.
        "bed_custom_texture" | "bed_custom_model" => {
            let slash = |c| matches!(c, '\\' | '/');
            value.contains("://") || value.chars().take(2).filter(|c| slash(*c)).count() == 2
        }
        _ => false,
    }
}

/// Whether a name for the G-code file has a folder in it
/// (`filename_format_leaves_folder`): within `{…}` and `[…]` a stroke and a
/// colon are reckoned with, but in a text there they are a path again.
fn leaves_folder(format: &str) -> bool {
    if format.contains('\\') || format.contains("..") {
        return true;
    }
    let (mut depth, mut text) = (0_usize, false);
    for c in format.chars() {
        match c {
            '"' if depth > 0 => text = !text,
            '/' if depth == 0 || text => return true,
            ':' if depth == 0 => return true,
            '{' | '[' if !text => depth += 1,
            '}' | ']' if !text => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

impl Model {
    /// Whether anything is set on an object, a part or a height range, but
    /// for its filament (`project_3mf_has_object_settings`).
    pub fn has_object_settings(&self) -> bool {
        self.objects.iter().any(|object| {
            (object.kept.as_deref())
                .is_some_and(|kept| !kept.settings().is_empty() || !kept.layer_ranges().is_empty())
                || (object.shape.parts.iter()).any(|part| {
                    (part.kept.as_deref()).is_some_and(|kept| !kept.settings().is_empty())
                })
        })
    }

    /// "Import geometry only": what is set on the objects, their parts and
    /// height ranges is left behind; their filaments, their paint and where
    /// the layers are finer stay. The reference leaves the height ranges on
    /// them, which says they are not kept either.
    pub fn leave_settings(&mut self) {
        for object in &mut self.objects {
            if let Some(kept) = &object.kept {
                object.kept = Some(Arc::new(kept.without_settings()));
            }
            let plain = (object.shape.parts.iter())
                .all(|part| (part.kept.as_deref()).is_none_or(|kept| kept.settings().is_empty()));
            if plain {
                continue;
            }
            let mut parts = object.shape.parts.clone();
            for part in &mut parts {
                if let Some(kept) = &part.kept {
                    part.kept = Some(Arc::new(kept.without_settings()));
                }
            }
            object.shape = Shape::keeping(parts, object.shape.ids.clone());
        }
    }

    /// "Import with object settings", into a project of `count` filaments:
    /// what a file from elsewhere may not set is taken out, and what is
    /// given or painted with a filament there is not goes to the first.
    pub fn fit_settings(&mut self, count: usize) -> MadeFit {
        let mut removed = 0;
        for object in &mut self.objects {
            if let Some(kept) = &object.kept {
                let (now, gone) = kept.without(&untrusted);
                if gone > 0 {
                    object.kept = Some(Arc::new(now));
                    removed += gone;
                }
            }
            let mut parts = object.shape.parts.clone();
            let mut gone_here = 0;
            for part in &mut parts {
                if let Some(kept) = &part.kept {
                    let (now, gone) = kept.without(&untrusted);
                    if gone > 0 {
                        part.kept = Some(Arc::new(now));
                        gone_here += gone;
                    }
                }
            }
            if gone_here > 0 {
                object.shape = Shape::keeping(parts, object.shape.ids.clone());
                removed += gone_here;
            }
        }
        let highest = Cell::new(0);
        self.renumber_objects(&|filament| {
            highest.set(highest.get().max(filament));
            if filament > count { 1 } else { filament }
        });
        MadeFit {
            removed,
            missing: Some(highest.get()).filter(|highest| *highest > count),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_file_from_elsewhere_may_not_set_is_known() {
        for (key, value) in [
            ("post_process", "/usr/bin/tidy"),
            ("print_host", "10.0.0.1"),
            ("filename_format", "../{input_filename_base}.gcode"),
            ("filename_format", "{if a}x{else}\"/tmp/\"{endif}/b.gcode"),
            ("bed_custom_model", "\\\\there\\share\\bed.stl"),
            ("bed_custom_texture", "https://there/bed.png"),
        ] {
            assert!(untrusted(key, value), "{key} {value}");
        }
        for (key, value) in [
            ("post_process", "\"\""),
            ("print_host", " "),
            (
                "filename_format",
                "{input_filename_base}_{total_weight / 2}.gcode",
            ),
            ("bed_custom_model", "/bed.stl"),
            ("wall_loops", "/usr"),
        ] {
            assert!(!untrusted(key, value), "{key} {value}");
        }
    }
}
