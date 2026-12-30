//! Whether a start with `--mcp` may go ahead (McpLaunchGuard.hpp). An agent
//! drives such a copy, so it must never run on a person's own profile: the
//! start is refused unless `--datadir` names a folder outside every place
//! where this app, EdgeSlicer or Bambu Studio keeps one, and unless the port
//! is one none of them uses for something else. Asked before anything reads
//! a data folder.

use std::{
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

/// What the command line asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub datadir: PathBuf,
    /// 0 lets the system pick.
    pub port: u16,
    /// A name for one of several copies on one data folder.
    pub instance: Option<String>,
    /// The page is served to a browser at this port, and no window opened.
    pub serve: Option<u16>,
    /// A file to open.
    pub model: Option<PathBuf>,
}

/// Reads the command line: None for a start without MCP.
pub fn asked(args: &[OsString], roots: &[PathBuf]) -> Result<Option<Launch>, String> {
    let mut mcp = false;
    let (mut datadir, mut port, mut instance, mut serve, mut model) =
        (None, None, None, None, None);
    let mut rest = args.iter().skip(1).peekable();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--mcp") => mcp = true,
            Some("--mcp-port") => {
                mcp = true;
                port = Some(rest.next().cloned().unwrap_or_default());
            }
            Some("--datadir") => datadir = Some(rest.next().cloned().unwrap_or_default()),
            Some("--mcp-instance") => instance = Some(rest.next().cloned().unwrap_or_default()),
            Some("--serve") => {
                let given = rest.next_if(|next| {
                    next.to_str().is_some_and(|text| {
                        !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
                    })
                });
                let given = match given {
                    Some(text) => (text.to_str())
                        .and_then(|text| text.parse().ok())
                        .ok_or("--serve needs a port up to 65535")?,
                    None => 0,
                };
                serve = Some(given);
            }
            Some(other) if other.starts_with('-') => {
                if mcp {
                    return Err(format!("{other} is not an option of a start with --mcp"));
                }
            }
            _ => model = model.or(Some(PathBuf::from(arg))),
        }
    }
    if !mcp {
        // Said rather than passed over: without --mcp the app runs on the
        // person's own folder, whatever folder was named.
        return match (&datadir, &instance) {
            (None, None) => Ok(None),
            _ => Err("--datadir and --mcp-instance belong to a start with --mcp".into()),
        };
    }
    if let Some(name) = &instance
        && !name.to_str().is_some_and(instance_name)
    {
        return Err("--mcp-instance needs a name of 1 to 32 letters, digits, '-' and '_' that starts with a letter or a digit".into());
    }
    let datadir = PathBuf::from(datadir.unwrap_or_default());
    if datadir.as_os_str().is_empty() {
        return Err("--mcp needs --datadir <scratch folder>: the MCP endpoint never runs on the default data folder".into());
    }
    if !datadir.is_absolute() {
        return Err("--mcp needs an absolute --datadir".into());
    }
    if roots.is_empty() {
        return Err(
            "--mcp cannot tell where this user's real profiles are, so no --datadir is safe".into(),
        );
    }
    if let Some(root) = roots.iter().find(|root| at_or_under(&datadir, root)) {
        return Err(format!(
            "--mcp refuses this --datadir: it is inside a folder that holds real profiles ({}); use a scratch folder elsewhere",
            root.display()
        ));
    }
    let port = match port {
        None => 0,
        Some(text) => {
            let port: u16 = (text.to_str())
                .and_then(|text| text.parse().ok())
                .ok_or("--mcp-port needs a port from 0 to 65535 (0 lets the system pick one)")?;
            if reserved(port) {
                return Err(format!(
                    "--mcp-port {port} is a port EdgeSlicer uses for something else; leave it out to let the system pick one"
                ));
            }
            port
        }
    };
    if let Some(port) = serve.filter(|port| reserved(*port)) {
        return Err(format!(
            "--serve {port} is a port EdgeSlicer uses for something else"
        ));
    }
    Ok(Some(Launch {
        datadir,
        port,
        instance: instance.and_then(|name| name.into_string().ok()),
        serve,
        model,
    }))
}

/// Ports EdgeSlicer uses on this computer: a sign-in's answer, its pages,
/// and the hub with Bambu Lab's sign-in (`port_reserved`).
pub fn reserved(port: u16) -> bool {
    matches!(port, 13618 | 13619 | 13640..=13659)
}

fn instance_name(name: &str) -> bool {
    let first = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric());
    first
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The folders that hold real profiles: the whole of the user's application
/// data, this app's own folder wherever it was put, and the portable folder
/// beside the program.
pub fn protected_roots() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let mut roots = Vec::new();
    for name in [
        "APPDATA",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "EDGE_DESKTOP_DATA",
    ] {
        roots.extend(var(name));
    }
    // The home folder as the system has it too: HOME can be set to anything.
    let homes = [var("HOME"), var("USERPROFILE"), std::env::home_dir()];
    let found = homes.iter().flatten().any(|home| home.is_dir());
    for home in homes.into_iter().flatten() {
        for inside in [
            "Library/Application Support",
            ".config",
            ".local/share",
            "AppData",
        ] {
            roots.push(home.join(inside));
        }
    }
    if !found {
        return Vec::new();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        roots.push(dir.join("data_dir"));
    }
    roots
}

/// The path with its links followed as far as it exists, and `..` taken out
/// of the rest.
fn full(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // A link's parent is that of what it leads to.
                plain = plain.canonicalize().unwrap_or(plain);
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    let mut missing = Vec::new();
    let mut at = plain.as_path();
    loop {
        if let Ok(real) = at.canonicalize() {
            return missing
                .iter()
                .rev()
                .fold(real, |path, name| path.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(up), Some(name)) => {
                missing.push(name.to_owned());
                at = up;
            }
            _ => return plain,
        }
    }
}

/// `path` is `root` or lies inside it (`at_or_under`), upper and lower case
/// alike where the system takes them so.
pub fn at_or_under(path: &Path, root: &Path) -> bool {
    let parts = |path: &Path| -> Vec<String> {
        full(path)
            .components()
            .map(|part| {
                let text = part.as_os_str().to_string_lossy();
                if cfg!(any(windows, target_os = "macos")) {
                    text.to_lowercase()
                } else {
                    text.into_owned()
                }
            })
            .collect()
    };
    parts(path).starts_with(&parts(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str], root: &Path) -> Result<Option<Launch>, String> {
        let args: Vec<OsString> = std::iter::once("edge-desktop")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        asked(&args, &[root.to_owned()])
    }

    #[test]
    fn a_start_without_mcp_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        for args in [
            &[][..],
            &["model.3mf"],
            &["--serve", "4710"],
            &["--serve"],
            &["--other"],
        ] {
            assert_eq!(read(args, home.path()), Ok(None), "{args:?}");
        }
        // But not one that names a folder it would not go by.
        assert!(read(&["--datadir", "/x"], home.path()).is_err());
        assert!(read(&["--mcp-instance", "a"], home.path()).is_err());
    }

    #[test]
    fn a_scratch_folder_is_taken_and_a_real_profile_never() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("Application Support");
        std::fs::create_dir_all(root.join("EdgeSlicer")).unwrap();
        let scratch = home.path().join("scratch");
        let text = |path: &Path| path.to_str().unwrap().to_owned();
        let launch = read(&["--mcp", "--datadir", &text(&scratch), "part.stl"], &root)
            .unwrap()
            .unwrap();
        assert_eq!(launch.datadir, scratch);
        assert_eq!((launch.port, launch.serve), (0, None));
        assert_eq!(launch.model.as_deref(), Some(Path::new("part.stl")));
        for refused in [
            root.clone(),
            root.join("EdgeSlicer"),
            root.join("EdgeSlicerRS").join("not there yet"),
            scratch
                .join("..")
                .join("Application Support")
                .join("BambuStudio"),
        ] {
            let error = read(&["--mcp", "--datadir", &text(&refused)], &root).unwrap_err();
            assert!(error.contains("real profiles"), "{error}");
        }
        for missing in [
            &["--mcp"][..],
            &["--mcp", "--datadir"],
            &["--mcp", "--datadir", "here"],
        ] {
            assert!(read(missing, &root).is_err(), "{missing:?}");
        }
        // With no telling where the profiles are, nothing is safe.
        let args = ["x", "--mcp", "--datadir", &text(&scratch)].map(OsString::from);
        assert!(asked(&args, &[]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_real_profile_is_seen_through() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("real");
        std::fs::create_dir(&root).unwrap();
        let link = home.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        for path in [link.clone(), link.join("inside")] {
            let error = read(&["--mcp", "--datadir", path.to_str().unwrap()], &root).unwrap_err();
            assert!(error.contains("real profiles"), "{error}");
        }
    }

    #[test]
    fn ports_and_names_are_checked() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("real");
        let scratch = home.path().join("scratch");
        let with = |more: &[&str]| {
            let mut args = vec!["--mcp", "--datadir", scratch.to_str().unwrap()];
            args.extend(more);
            read(&args, &root)
        };
        assert_eq!(with(&["--mcp-port", "4999"]).unwrap().unwrap().port, 4999);
        for port in ["13618", "13619", "13640", "13659", "-1", "65536", "x", ""] {
            assert!(with(&["--mcp-port", port]).is_err(), "{port}");
        }
        assert_eq!(with(&["--serve"]).unwrap().unwrap().serve, Some(0));
        assert_eq!(
            with(&["--serve", "4712"]).unwrap().unwrap().serve,
            Some(4712)
        );
        assert!(with(&["--serve", "13619"]).is_err());
        assert!(with(&["--mcp-instance", "one-2"]).is_ok());
        for name in ["", "-a", "a b", "../x", &"a".repeat(33)] {
            assert!(with(&["--mcp-instance", name]).is_err(), "{name}");
        }
        assert!(with(&["--unknown"]).is_err());
    }
}
