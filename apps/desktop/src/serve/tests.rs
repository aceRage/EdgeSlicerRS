//! What holds of the page's own files.

use std::collections::BTreeMap;

/// The classes a style sheet gives a rule of their own: those that stand
/// alone in a selector (`.name { … }`, `.name, … { … }`).
fn own_classes(sheet: &str) -> Vec<String> {
    let mut bare = String::new();
    let mut rest = sheet;
    while let Some((before, comment)) = rest.split_once("/*") {
        bare.push_str(before);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    bare.push_str(rest);
    let selectors = (bare.split('{')).map(|text| text.rsplit(['}', ';']).next().unwrap_or(""));
    (selectors.flat_map(|selector| selector.split(',')))
        .filter_map(|one| one.trim().strip_prefix('.'))
        .filter(|name| {
            (name.chars()).all(|each| each.is_ascii_alphanumeric() || each == '-' || each == '_')
        })
        .map(str::to_owned)
        .collect()
}

/// All style sheets are on the one page: a class that two of them lay out
/// is two parts of the page that took the same name, and each spoils the
/// other's (the sidebar's nozzles and the table of a filament's values).
#[test]
fn a_class_is_laid_out_in_one_style_sheet() {
    assert_eq!(
        own_classes("/* .no { } */ .a { x: y; } .b, .c-d { } .a .e { } @media (x) { .f { } }"),
        ["a", "b", "c-d", "f"]
    );
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut sheets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind == "css") {
                let file = path.file_name().unwrap().to_string_lossy().into_owned();
                for class in own_classes(&std::fs::read_to_string(&path).unwrap()) {
                    let files = sheets.entry(class).or_default();
                    if !files.contains(&file) {
                        files.push(file.clone());
                    }
                }
            }
        }
    }
    assert!(sheets.len() > 100, "{} classes", sheets.len());
    sheets.retain(|_, files| files.len() > 1);
    assert!(sheets.is_empty(), "laid out twice: {sheets:?}");
}
