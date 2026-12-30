//! What each tool does, by the family the reference keeps it in
//! (src/slic3r/GUI/Mcp/Tools), and what several of them need
//! (ToolsCommon.cpp).

mod app;
mod gcode;
mod heights;
mod objects;
mod painting;
mod plates;
mod presets;
mod pretend;
mod projects;
mod settings;
mod views;
mod widgets;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::{Value, json};

use super::{Fail, Mcp, catalogue::Entry};

/// Every tool there is here.
pub const ALL: &[&[Entry]] = &[
    app::TOOLS,
    projects::TOOLS,
    objects::TOOLS,
    heights::TOOLS,
    plates::TOOLS,
    gcode::TOOLS,
    presets::TOOLS,
    settings::TOOLS,
    painting::TOOLS,
    widgets::TOOLS,
    views::TOOLS,
    pretend::TOOLS,
];

/// How long the page may take to put up what a tool changed.
const SHOW: Duration = Duration::from_secs(60);

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// An index among the arguments, once the schema let it through.
fn index(args: &Value, key: &str) -> Option<usize> {
    args[key].as_f64().map(|number| number as usize)
}

/// The project shown, with the scene the 3D view draws.
struct Stand {
    project: Value,
    scene: Value,
}

impl Stand {
    fn of(mcp: &Mcp) -> Result<Self, Fail> {
        Ok(Self {
            project: mcp.ask("project", json!({}))?,
            scene: mcp.ask("scene", json!({}))?,
        })
    }

    fn objects(&self) -> &[Value] {
        list(&self.scene, "objects")
    }

    /// The object of an index (`check_object`).
    fn object(&self, index: usize) -> Result<&Value, Fail> {
        self.objects().get(index).ok_or_else(|| {
            let count = self.objects().len();
            Fail::new(
                "no_such_object",
                format!("There is no object {index}: the project has {count}"),
            )
            .with(json!({ "objects": count }))
        })
    }

    /// The copies of an object, as the scene places them.
    fn copies(&self, index: usize) -> Vec<&Value> {
        list(&self.scene, "placings")
            .iter()
            .filter(|copy| copy["object"] == json!(index))
            .collect()
    }

    fn plates(&self) -> &[Value] {
        list(&self.project, "plates")
    }

    /// Which plate is shown; the first when the project has none of its own.
    fn current(&self) -> usize {
        (self.plates().iter())
            .position(|plate| plate["id"] == self.project["plate"])
            .unwrap_or(0)
    }

    /// The plate of an index, else the current one: the index, and the
    /// number the session knows it by (null for a model without plates).
    fn plate(&self, asked: Option<usize>) -> Result<(usize, Value), Fail> {
        let at = asked.unwrap_or_else(|| self.current());
        let count = self.plates().len().max(1);
        if at >= count {
            let text = format!("There is no plate {at}: the project has {count}");
            return Err(Fail::new("no_such_plate", text).with(json!({ "plates": count })));
        }
        Ok((
            at,
            self.plates()
                .get(at)
                .map_or(Value::Null, |plate| plate["id"].clone()),
        ))
    }

    /// The plate an object's first copy stands on, -1 for none.
    fn plate_of(&self, object: usize) -> i64 {
        (self.copies(object).first())
            .and_then(|copy| (self.plates().iter()).position(|plate| plate["id"] == copy["plate"]))
            .map_or(-1, |at| at as i64)
    }
}

impl Mcp {
    /// Puts what a tool changed on the page: the page reads the projects,
    /// the one shown and its settings again, as after a change of its own.
    /// `tab` is gone to, where it is given.
    fn shown(&self, tab: Option<&str>) -> Result<(), Fail> {
        match self.page() {
            Some(page) => page
                .ask("refresh", &json!({ "tab": tab }), SHOW)
                .map(|_| ()),
            None => Ok(()),
        }
    }

    /// One edit of what stands on the plates (`scene_edit`), a step of the
    /// undo history. Gives what the session answered.
    fn edit(&self, args: Value) -> Result<Value, Fail> {
        self.no_viewer()?;
        let answer = self.ask("scene_edit", args)?;
        self.shown(Some("prepare"))?;
        Ok(answer)
    }

    /// Refuses what works on a project while a file of G-code is looked at.
    fn no_viewer(&self) -> Result<(), Fail> {
        if self.ask("project", json!({}))?["preview_only"] == true {
            let text = "A G-code file is open, not a project: project_new or project_open first";
            return Err(Fail::new("gcode_viewer", text));
        }
        Ok(())
    }

    /// A question of the session's: put up as the page puts it, and waited
    /// for, so that the caller answers it as a dialog. Without a page there
    /// is nobody to ask. `one` when it only tells something.
    fn question(&self, asked: &Value) -> Result<bool, Fail> {
        let one = asked["no"].is_null();
        if let Some(page) = self.page() {
            let args = json!({ "title": asked["title"], "text": asked["text"], "yes": asked["yes"], "no": asked["no"] });
            let answer = page.ask("question", &args, Duration::from_secs(3600))?;
            return Ok(one || answer == true);
        }
        if one {
            return Ok(true);
        }
        let text = asked["text"].as_str().unwrap_or_default();
        Err(Fail::new(
            "asks",
            format!("The app asks first, and this copy has no page to ask on: {text}"),
        )
        .with(json!({ "question": asked })))
    }

    /// Makes a call that may ask before it does something, until nothing is
    /// left to ask (settings.js `answered`).
    fn answered(&self, name: &str, args: &Value) -> Result<Value, Fail> {
        let mut answers: Vec<&str> = Vec::new();
        loop {
            let mut args = args.clone();
            args["answers"] = json!(answers);
            let answer = self.ask(name, args)?;
            let question = &answer["question"];
            if question.is_null() {
                return Ok(answer);
            }
            answers.push(if self.question(question)? {
                "yes"
            } else {
                "no"
            });
        }
    }
}

/// What an edit's step is called in the history.
fn label(answer: &Value) -> Value {
    answer["project"]["edit"]["undo"].clone()
}

// ---- files (ReachTools.cpp, AgentFiles) ----

/// A file of the caller's, only ever read: a full path to one of this
/// computer, with one of these endings.
fn local_file(path: &str, endings: &[&str]) -> Result<PathBuf, Fail> {
    let refuse = |code: &str, text: String| Err(Fail::new(code, text));
    let given = Path::new(path);
    if path.contains("://") {
        return refuse(
            "not_local",
            "An address is not opened: give a path of this computer".into(),
        );
    }
    if path.starts_with("\\\\") || path.starts_with("//") {
        return refuse(
            "not_local",
            "A path of another computer is not opened".into(),
        );
    }
    if !given.is_absolute() {
        return refuse("invalid_path", "The path must be a full one".into());
    }
    let whole = std::fs::canonicalize(given)
        .map_err(|_| Fail::new("no_such_file", format!("There is no file {path}")))?;
    // Where a link leads counts; Windows gives a drive's own path this mark.
    if whole.to_string_lossy().starts_with("\\\\?\\UNC\\") {
        return refuse("not_local", "The path leads to another computer".into());
    }
    if !whole.is_file() {
        return refuse("no_such_file", format!("{path} is not a file"));
    }
    let name = path.to_lowercase();
    if !endings.iter().any(|ending| name.ends_with(ending)) {
        let text = format!("The file must end in one of {}", endings.join(", "));
        return refuse("wrong_type", text);
    }
    Ok(given.to_owned())
}

/// `<datadir>/mcp/out/<name>`, the one place a tool writes to: a file's
/// name only, with the ending put on where it lacks one of `endings`.
fn out_file(mcp: &Mcp, name: &str, endings: &[&str], overwrite: bool) -> Result<PathBuf, Fail> {
    let plain = !name.is_empty()
        && name.len() <= 120
        && !name.starts_with(['.', ' ', '-'])
        && !name.ends_with(['.', ' '])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_.".contains(c));
    // Names Windows keeps for its devices.
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    if !plain || device {
        let text = "name is a file name of letters, digits, space, '-', '_' and '.', not a path";
        return Err(Fail::new("invalid_name", text));
    }
    let lower = name.to_lowercase();
    let name = match endings.iter().any(|ending| lower.ends_with(ending)) {
        true => name.to_owned(),
        false => format!("{name}{}", endings[0]),
    };
    let folder = mcp.datadir.join("mcp").join("out");
    std::fs::create_dir_all(&folder).map_err(|error| {
        Fail::new(
            "write_failed",
            format!("mcp/out could not be made: {error}"),
        )
    })?;
    let path = folder.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(there) if !there.is_file() => Err(Fail::new(
            "write_failed",
            "There is something else of that name in mcp/out",
        )),
        Ok(_) if !overwrite => {
            let text = "There is a file of that name already: pass overwrite: true to replace it";
            Err(Fail::new("exists", text).with(json!({ "path": path })))
        }
        _ => Ok(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_local_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Cube.STL");
        std::fs::write(&file, b"solid").unwrap();
        let code = |path: &str| match local_file(path, &[".stl"]) {
            Ok(_) => "ok".to_owned(),
            Err(fail) => fail.data["code"].as_str().unwrap().to_owned(),
        };
        assert_eq!(code(file.to_str().unwrap()), "ok");
        assert_eq!(code("https://example.com/a.stl"), "not_local");
        assert_eq!(code("\\\\server\\share\\a.stl"), "not_local");
        assert_eq!(code("a.stl"), "invalid_path");
        assert_eq!(
            code(dir.path().join("none.stl").to_str().unwrap()),
            "no_such_file"
        );
        let other = dir.path().join("a.txt");
        std::fs::write(&other, b"").unwrap();
        assert_eq!(code(other.to_str().unwrap()), "wrong_type");
    }

    #[test]
    fn a_tool_writes_to_one_folder_only() {
        let copy = crate::mcp::tests::copy();
        let out = |name: &str| out_file(&copy.mcp, name, &[".3mf"], false);
        assert!(out("a b-1").unwrap().ends_with("mcp/out/a b-1.3mf"));
        assert!(out("Name.3MF").unwrap().ends_with("mcp/out/Name.3MF"));
        for name in [
            "", "../a", "a/b", "a\\b", ".hidden", "a.", "con", "LPT1.3mf", "a:b", "-x",
        ] {
            assert_eq!(
                out(name).unwrap_err().data["code"],
                "invalid_name",
                "{name}"
            );
        }
        std::fs::write(out("there").unwrap(), b"x").unwrap();
        assert_eq!(out("there").unwrap_err().data["code"], "exists");
        assert!(out_file(&copy.mcp, "there", &[".3mf"], true).is_ok());
    }
}
