//! Which of the two fields for more sparse infill on short layers
//! (`consistent_layer_time_infill_lines_max`,
//! `consistent_layer_time_infill_density_max`) can be set, and why not
//! (ConsistentLayerTimeInfill.cpp `consistent_layer_time_infill_page_blocks`,
//! `consistent_layer_time_infill_field_note`). One that the process has no
//! use for can still be set where an object, a part or a height range is
//! laid in a pattern of its own that has, or a plate is printed layer by
//! layer, or not as a vase, by settings of its own.

use std::collections::BTreeMap;

use edge_engine::Model;

use super::{Book, pages, rules::Config};
use crate::api::i18n::{fill, tr};

const LINES: &str = "consistent_layer_time_infill_lines_max";
const DENSITY: &str = "consistent_layer_time_infill_density_max";

/// The settings of a part's own that decide.
const OF_A_PART: [&str; 5] = [
    "sparse_infill_pattern",
    "sparse_infill_density",
    "sparse_infill_rotate_template",
    "infill_combination",
    "adaptive_infill_mode",
];

/// What a project sets for less than all of it.
#[derive(Default, Hash)]
pub(super) struct OwnFill {
    /// What each object, part and height range that sets one of
    /// [`OF_A_PART`] for itself has of them, the object's own under its
    /// parts' and those under the ranges'.
    parts: Vec<BTreeMap<String, String>>,
    /// Each plate's own print sequence and "Spiral vase", where it has one.
    plates: Vec<(Option<String>, Option<bool>)>,
}

pub(super) fn own_fill(model: &Model) -> OwnFill {
    let over = |under: &BTreeMap<String, String>, own: &[(String, String)]| {
        let mut all = under.clone();
        let mut any = false;
        for (key, value) in own {
            if OF_A_PART.contains(&key.as_str()) {
                all.insert(key.clone(), value.clone());
                any = true;
            }
        }
        any.then_some(all)
    };
    let mut found = Vec::new();
    for object in model.objects() {
        let whole = over(&BTreeMap::new(), &object.settings());
        let base = whole.clone().unwrap_or_default();
        let mut parts = vec![base.clone()];
        found.extend(whole);
        for part in object.shape().parts() {
            let own = part.kept.as_deref().map(|kept| kept.settings());
            if let Some(all) = over(&base, &own.unwrap_or_default()) {
                parts.push(all.clone());
                found.push(all);
            }
        }
        for range in object.layer_ranges() {
            found.extend(parts.iter().filter_map(|part| over(part, &range.settings)));
        }
    }
    found.sort_unstable();
    found.dedup();
    let plates = (model.plates().iter())
        .map(|plate| {
            let own = plate.settings();
            (own.print_sequence.clone(), own.spiral_mode)
        })
        .collect();
    OwnFill {
        parts: found,
        plates,
    }
}

/// Why a field does nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Block {
    Vase,
    ByObject,
    NoTarget,
    NoSparse,
    Solid,
    Combined,
    Graded,
    Pattern,
    Turned,
}

/// Why neither or one of them does anything with the settings `text` gives
/// (`consistent_layer_time_infill_region_blocks`).
fn blocks<'a>(text: impl Fn(&str) -> &'a str) -> [Option<Block>; 2] {
    let number =
        |key: &str| -> f64 { (text(key).trim_end_matches('%').trim().parse()).unwrap_or(0.0) };
    let pattern = text("sparse_infill_pattern");
    let density = number("sparse_infill_density");
    let both = match () {
        () if density <= 0.0 => Some(Block::NoSparse),
        () if density >= 100.0 - 1e-6 => Some(Block::Solid),
        () if matches!(text("infill_combination"), "1" | "true") => Some(Block::Combined),
        () if matches!(pattern, "gyroid" | "tpmsd" | "tpmsfk")
            && !matches!(text("adaptive_infill_mode"), "" | "disabled") =>
        {
            Some(Block::Graded)
        }
        () => None,
    };
    if both.is_some() {
        return [both; 2];
    }
    let lines = matches!(
        pattern,
        "rectilinear"
            | "zig-zag"
            | "alignedrectilinear"
            | "grid"
            | "cubic"
            | "tri-hexagon"
            | "honeycomb"
            | "gyroid"
            | "tpmsd"
            | "tpmsfk"
            | "crosshatch"
    );
    let density = match pattern {
        "rectilinear" | "zig-zag" | "line" => {
            (!text("sparse_infill_rotate_template").is_empty()).then_some(Block::Turned)
        }
        _ => Some(Block::Pattern),
    };
    [(!lines).then_some(Block::Pattern), density]
}

/// The two fields that are greyed out for `config`, the process's settings,
/// each with why.
pub(super) fn greyed(config: &Config<'_>, own: &OwnFill) -> Vec<(&'static str, String)> {
    if !config.on("consistent_layer_time") {
        // Neither is shown.
        return Vec::new();
    }
    let print = |vase: bool, by_object: bool| match () {
        () if vase => Some(Block::Vase),
        () if by_object => Some(Block::ByObject),
        () if config.number("consistent_layer_time_target") <= 0.0 => Some(Block::NoTarget),
        () => None,
    };
    let (vase, by_object) = (
        config.on("spiral_mode"),
        config.is("print_sequence", "by object"),
    );
    // One plate they do something on is enough.
    let whole = print(vase, by_object).filter(|_| {
        !own.plates.iter().any(|(sequence, spiral)| {
            let by_object = (sequence.as_deref()).map_or(by_object, |own| own == "by object");
            print(spiral.unwrap_or(vase), by_object).is_none()
        })
    });
    let mut why = match whole {
        Some(block) => [Some(block); 2],
        None => blocks(|key| config.text(key)),
    };
    if whole.is_none() {
        for part in &own.parts {
            let theirs = blocks(|key| part.get(key).map_or(config.text(key), |text| text.trim()));
            for (why, theirs) in why.iter_mut().zip(theirs) {
                *why = why.and(theirs).and(*why);
            }
        }
    }
    let pattern = || {
        let option = &pages(Book::Process).json["options"]["sparse_infill_pattern"];
        let value = match config.text("sparse_infill_pattern") {
            "zig-zag" => "rectilinear",
            value => value,
        };
        (option["values"].as_array())
            .and_then(|values| values.iter().position(|each| each == value))
            .and_then(|at| option["labels"][at].as_str())
            .map_or_else(|| value.to_owned(), tr)
    };
    let said = |density: bool, block: Block| match block {
        Block::Vase => tr("Greyed out: it does nothing in spiral vase mode."),
        Block::ByObject => tr("Greyed out: it does nothing when printing by object."),
        Block::NoTarget => tr("Greyed out: it needs a \"Target layer time\" above 0."),
        Block::NoSparse => tr("Greyed out: there is no sparse infill."),
        Block::Solid => tr("Greyed out: the sparse infill is already solid."),
        Block::Combined => tr("Greyed out: it does not work with \"Infill combination\"."),
        Block::Graded => tr("Greyed out: it does not work with \"Adaptive density\"."),
        Block::Pattern if density => fill(
            &tr("Greyed out: %1% can't change density per layer."),
            &[&pattern()],
        ),
        Block::Pattern => fill(&tr("Greyed out: %1% takes no extra lines."), &[&pattern()]),
        Block::Turned => {
            tr("Greyed out: the density can't change per layer with a rotation template.")
        }
    };
    ([LINES, DENSITY].into_iter().zip(why))
        .filter_map(|(key, block)| Some((key, said(key == DENSITY, block?))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(more: &str, own: &OwnFill) -> [Option<String>; 2] {
        let mut settings = edge_config::reference_defaults().clone();
        let set = format!(
            r#"{{"consistent_layer_time": "1", "consistent_layer_time_target": "20",
                "sparse_infill_density": "15%", "sparse_infill_pattern": "crosshatch"{more}}}"#
        );
        settings.overlay(&edge_config::Settings::from_json(&set).unwrap());
        let all = greyed(&Config(&settings), own);
        [LINES, DENSITY]
            .map(|key| (all.iter().find(|(own, _)| *own == key)).map(|(_, why)| why.clone()))
    }

    #[test]
    fn a_field_the_process_has_no_use_for_says_why() {
        let none = OwnFill::default();
        let of = |pattern: &str| format!(r#", "sparse_infill_pattern": "{pattern}""#);
        let [lines, density] = said("", &none);
        assert_eq!(lines, None);
        assert_eq!(
            density.unwrap(),
            "Greyed out: Cross Hatch can't change density per layer."
        );
        assert_eq!(said(&of("rectilinear"), &none), [None, None]);
        let [lines, density] = said(&of("line"), &none);
        assert_eq!(
            (lines.unwrap().as_str(), density),
            ("Greyed out: Line takes no extra lines.", None)
        );
        for (set, why) in [
            (r#", "spiral_mode": "1""#, "spiral vase"),
            (r#", "print_sequence": "by object""#, "by object"),
            (r#", "consistent_layer_time_target": "0""#, "above 0"),
            (r#", "sparse_infill_density": "0%""#, "no sparse infill"),
            (r#", "sparse_infill_density": "100%""#, "already solid"),
            (r#", "infill_combination": "1""#, "Infill combination"),
        ] {
            for own in said(set, &none) {
                assert!(
                    own.as_ref().is_some_and(|own| own.contains(why)),
                    "{set}: {own:?}"
                );
            }
        }
        let turned = format!(
            r#"{}, "sparse_infill_rotate_template": "45""#,
            of("rectilinear")
        );
        let [lines, density] = said(&turned, &none);
        assert!(lines.is_none() && density.unwrap().contains("rotation template"));
        assert_eq!(
            said(r#", "consistent_layer_time": "0""#, &none),
            [None, None]
        );
    }

    /// An object laid in lines of its own can have its density raised.
    #[test]
    fn an_objects_own_pattern_keeps_a_field_open() {
        let own = |pattern: &str| {
            let parts = vec![BTreeMap::from([(
                "sparse_infill_pattern".to_owned(),
                pattern.to_owned(),
            )])];
            OwnFill {
                parts,
                ..OwnFill::default()
            }
        };
        assert_eq!(said("", &own("line")), [None, None]);
        assert!(said("", &own("grid"))[1].is_some());
        // Not where the print has no use for either.
        let vase = r#", "spiral_mode": "1""#;
        assert!(said(vase, &own("line")).iter().all(Option::is_some));
    }
    /// A plate printed in another way than the project's keeps them open,
    /// and one that is not does not.
    #[test]
    fn a_plate_with_a_sequence_of_its_own_keeps_a_field_open() {
        let plates = |plates: &[(Option<&str>, Option<bool>)]| OwnFill {
            plates: (plates.iter())
                .map(|(sequence, spiral)| (sequence.map(str::to_owned), *spiral))
                .collect(),
            ..OwnFill::default()
        };
        let lines = r#", "sparse_infill_pattern": "rectilinear""#;
        let by_object = format!(r#"{lines}, "print_sequence": "by object""#);
        let vase = format!(r#"{lines}, "spiral_mode": "1""#);
        let open = [None, None];
        assert_eq!(
            said(
                &by_object,
                &plates(&[(None, None), (Some("by layer"), None)])
            ),
            open
        );
        assert_eq!(said(&vase, &plates(&[(None, Some(false))])), open);
        // Of a vase only the sequence changed, or the other way round.
        assert!(said(&vase, &plates(&[(Some("by layer"), None)]))[0].is_some());
        assert!(said(&by_object, &plates(&[(None, Some(true))]))[0].is_some());
        // Nor without a target; and a plate of its own closes none.
        let no_target = format!(r#"{by_object}, "consistent_layer_time_target": "0""#);
        assert!(said(&no_target, &plates(&[(Some("by layer"), None)]))[0].is_some());
        assert_eq!(said(lines, &plates(&[(Some("by object"), None)])), open);
    }
}
