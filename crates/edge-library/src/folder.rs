//! The folders a person picked.

use std::collections::HashSet;

use serde_json::{Value, json};

/// A folder of the Library, with what its owner says of everything in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// With `/` between its parts and none at its end.
    pub path: String,
    /// Whether the folders in it count as well.
    pub recursive: bool,
    pub category: String,
    pub vendor: String,
    /// What its files may be used for; goes before what a file says.
    pub license: String,
}

impl Folder {
    /// The folder at `path`, with those in it and nothing said of it.
    pub fn new(path: &str) -> Self {
        Self {
            path: tidy(path),
            recursive: true,
            ..Self::default()
        }
    }
}

/// A path as it is kept and compared (`norm`): `/` between the parts, and
/// none at the end but a root's own.
pub(crate) fn tidy(path: &str) -> String {
    let mut path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    while path.len() > 1 && path.ends_with('/') && !(path.len() == 3 && path[1..].starts_with(':'))
    {
        path.pop();
    }
    path
}

/// Whether `path` is `root` or in it.
pub(crate) fn within(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || root.ends_with('/') || rest.starts_with('/'))
}

/// The last part of a path, or the whole of a root.
pub fn leaf(path: &str) -> &str {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    if leaf.is_empty() { path } else { leaf }
}

/// The folder whose files those right in `dir` are: the deepest that takes
/// them in.
pub(crate) fn owner(folders: &[Folder], dir: &str) -> Option<usize> {
    (folders.iter().enumerate())
        .filter(|(_, folder)| folder.path == dir || (folder.recursive && within(dir, &folder.path)))
        // The first of two alike, as the list keeps it.
        .max_by_key(|(at, folder)| (folder.path.len(), usize::MAX - at))
        .map(|(at, _)| at)
}

/// The folders as the settings keep them (`home_library_folders`): what is
/// no folder is left out, and one listed twice counts once.
pub fn folders_from_json(kept: &Value) -> Vec<Folder> {
    let mut seen = HashSet::new();
    (kept.as_array().into_iter().flatten())
        .filter_map(|folder| {
            let path = folder.get("path")?.as_str()?;
            let path = tidy(path);
            if path.trim().is_empty() || !seen.insert(path.clone()) {
                return None;
            }
            let text = |key: &str| {
                let text = folder.get(key).and_then(Value::as_str);
                text.unwrap_or_default().trim().to_owned()
            };
            Some(Folder {
                path,
                recursive: (folder.get("recursive").and_then(Value::as_bool)).unwrap_or(true),
                category: text("category"),
                vendor: text("vendor"),
                license: text("license"),
            })
        })
        .collect()
}

pub fn folders_to_json(folders: &[Folder]) -> Value {
    (folders.iter())
        .map(|folder| {
            json!({
                "path": folder.path, "recursive": folder.recursive,
                "category": folder.category, "vendor": folder.vendor,
                "license": folder.license,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_back_as_they_were_kept_and_tidy() {
        let kept = json!([
            { "path": "/models/", "category": " Gifts ", "vendor": "Ada" },
            { "path": "/models", "category": "again" },
            { "path": "/share", "recursive": false, "license": "Personal" },
            { "path": "  " }, { "recursive": true }, 7,
        ]);
        let folders = folders_from_json(&kept);
        assert_eq!(folders.len(), 2);
        assert_eq!(
            (&*folders[0].path, &*folders[0].category),
            ("/models", "Gifts")
        );
        assert!(folders[0].recursive && !folders[1].recursive);
        assert_eq!(folders_from_json(&folders_to_json(&folders)), folders);
        for none in [json!(null), json!("x"), json!({})] {
            assert!(folders_from_json(&none).is_empty());
        }
        assert_eq!(
            (&*tidy("/"), &*tidy("C:/"), &*tidy("a//")),
            ("/", "C:/", "a")
        );
    }

    #[test]
    fn a_file_is_the_deepest_folders_that_takes_it_in() {
        let mut folders = [
            Folder::new("/a"),
            Folder::new("/a/b"),
            Folder::new("/a/b/c"),
        ];
        folders[1].recursive = false;
        let of = |dir| owner(&folders, dir);
        assert_eq!(
            (of("/a"), of("/a/b"), of("/a/b/d")),
            (Some(0), Some(1), Some(0))
        );
        assert_eq!((of("/a/b/c/x"), of("/ab"), of("/")), (Some(2), None, None));
        assert_eq!(owner(&[Folder::new("/")], "/x"), Some(0));
        assert_eq!((leaf("/a/b"), leaf("/")), ("b", "/"));
    }
}
