//! What a copy an agent drives notes down, for `app_log`: what it refused,
//! the calls that failed, what went wrong in the page. Kept in
//! `<datadir>/log/`, and in no other start.

use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

/// The levels, least first, as the reference names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warning,
    Error,
    Fatal,
}

const NAMES: [&str; 6] = ["trace", "debug", "info", "warning", "error", "fatal"];

impl Level {
    pub fn named(name: &str) -> Option<Self> {
        use Level::{Debug, Error, Fatal, Info, Trace, Warning};
        let at = NAMES.iter().position(|one| *one == name)?;
        Some([Trace, Debug, Info, Warning, Error, Fatal][at])
    }
}

static LOG: OnceLock<(PathBuf, Mutex<File>)> = OnceLock::new();

/// Starts the log of this run.
pub fn open(datadir: &Path) -> std::io::Result<()> {
    let dir = datadir.join("log");
    std::fs::create_dir_all(&dir)?;
    let name = chrono::Local::now().format("%Y-%m-%d-%H-%M-%S");
    let path = dir.join(format!("{name}-{}.log", std::process::id()));
    let file = File::create(&path)?;
    let _ = LOG.set((path, Mutex::new(file)));
    Ok(())
}

pub fn path() -> Option<&'static Path> {
    LOG.get().map(|(path, _)| path.as_path())
}

/// Notes `text`, once a log was started.
pub fn line(level: Level, text: &str) {
    if let Some((_, file)) = LOG.get() {
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let mut file = file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = writeln!(file, "[{}]\t{time}:{text}", NAMES[level as usize]);
    }
}

/// The last whole entries of `text` at or above `least`, `most` lines at
/// the most; an entry longer than that alone gives its first lines
/// (McpLogTail.cpp).
pub fn tail(text: &str, least: Option<Level>, most: usize) -> Vec<String> {
    let mut entries: Vec<(Option<Level>, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        let level = line
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .and_then(|(name, _)| Level::named(name));
        match entries.last_mut() {
            Some((_, lines)) if level.is_none() => lines.push(line),
            _ => entries.push((level, vec![line])),
        }
    }
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut count = 0;
    for (level, mut lines) in entries.into_iter().rev() {
        if least.is_some_and(|least| level.is_none_or(|level| level < least)) {
            continue;
        }
        if count + lines.len() > most {
            if count == 0 {
                lines.truncate(most);
                out.push(lines);
            }
            break;
        }
        count += lines.len();
        out.push(lines);
    }
    out.into_iter().rev().flatten().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_holds_whole_entries_of_a_level() {
        let text = "[info]\ta\n[warning]\tb\nmore of b\n[info]\tc\n[error]\td\n";
        assert_eq!(tail(text, None, 2), ["[info]\tc", "[error]\td"]);
        assert_eq!(
            tail(text, Some(Level::Warning), 10),
            ["[warning]\tb", "more of b", "[error]\td"]
        );
        // The entry before does not fit whole, so it is left out.
        assert_eq!(tail(text, Some(Level::Warning), 2), ["[error]\td"]);
        assert_eq!(tail("[info]\ta\nb\nc\n", None, 2), ["[info]\ta", "b"]);
        assert!(tail("", None, 5).is_empty());
    }
}
