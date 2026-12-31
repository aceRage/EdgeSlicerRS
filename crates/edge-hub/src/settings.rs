//! What a hub keeps of itself: the link phones are paired with, who it is,
//! and the switches (RemoteHub.cpp `settings.json`). Kept in one file that
//! only its owner may read, written when something changed and never on a
//! clock, since a hub may live on an SD card.

use std::path::{Path, PathBuf};

use edge_devices::hosts::kept::write_whole;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};

use crate::known::KnownDevices;

/// The links replaced that still get a page saying so.
const OLD_LINKS: usize = 3;
/// Letters and digits with none that looks like another (`random_token`):
/// 32 of them, five bits each.
const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
/// 130 bits. The C++ hub's have 14 letters, 70 bits; the apps take up to 64.
const TOKEN: usize = 26;

pub struct Settings {
    file: PathBuf,
    /// Whether phones may reach the hub at all ("phone access").
    pub phone: bool,
    /// What the link carries. Never in a log or an error.
    pub token: String,
    /// 1 for the first link, one more for each made since; never less.
    pub token_version: u64,
    pub old_tokens: Vec<String>,
    /// This hub, for as long as its folder lives: 32 hexadecimal digits.
    pub instance: String,
    /// Its key pair (PKCS#8), and what is told of it: the public half, and
    /// the start of that one's SHA-256 (`hubid`).
    key: Vec<u8>,
    pub public_key: String,
    pub hubid: String,
    /// What the ids that hide a printer's own are made with
    /// (`crate::printers::Hide`); it stays, so the ids do.
    pub ids: String,
    /// The name it goes by; empty for the one made of the computer's.
    pub name: String,
    /// "Allow pairing requests from phones on this network".
    pub lan_pairing: bool,
    /// "Reconnect known phones automatically".
    pub reconnect_known: bool,
    pub known: KnownDevices,
    /// The port it had last, which the phones know.
    pub port: Option<u16>,
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Bytes nobody can guess.
pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    (SystemRandom::new().fill(&mut bytes))
        .map_err(|_| "The system gave no random numbers.".to_owned())?;
    Ok(bytes)
}

fn new_token() -> Result<String, String> {
    let bytes = random::<TOKEN>()?;
    Ok((bytes.iter())
        .map(|byte| char::from(LETTERS[usize::from(byte % 32)]))
        .collect())
}

/// What a kept token must look like: what the apps take (HubUrl).
fn is_token(text: &str) -> bool {
    (14..=64).contains(&text.len())
        && (text.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

impl Settings {
    /// Those of the hub in `folder`, made there the first time. A file that
    /// cannot be read is said, and left alone: a new one would cut off every
    /// phone paired.
    pub fn open(folder: &Path) -> Result<Self, String> {
        let file = folder.join("settings.json");
        let read = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| format!("{} is not the hub's settings.", file.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(format!("{}: {error}", file.display())),
        };
        let text = |key: &str| read[key].as_str().unwrap_or_default().to_owned();
        let pair = |bytes: &[u8]| Ed25519KeyPair::from_pkcs8(bytes).ok();
        let kept = unhex(&text("key")).and_then(|bytes| Some((pair(&bytes)?, bytes)));
        let (pair, key) = match kept {
            Some(kept) => kept,
            None => {
                let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                    .map_err(|_| "The system gave no random numbers.".to_owned())?;
                let key = made.as_ref().to_vec();
                (pair(&key).ok_or("The hub's key was not made.")?, key)
            }
        };
        let public = pair.public_key().as_ref();
        let sum = digest::digest(&digest::SHA256, public);
        let is_instance = |text: &String| text.len() == 32 && unhex(text).is_some();
        let old = read["old_tokens"].as_array().into_iter().flatten();
        let made = Self {
            phone: read["phone"].as_bool().unwrap_or(false),
            token: match Some(text("token")).filter(|t| is_token(t)) {
                Some(token) => token,
                None => new_token()?,
            },
            token_version: read["token_version"].as_u64().unwrap_or(1).max(1),
            old_tokens: old
                .filter_map(|t| Some(t.as_str()?.to_owned()))
                .filter(|t| is_token(t))
                .take(OLD_LINKS)
                .collect(),
            instance: match Some(text("hub_instance")).filter(is_instance) {
                Some(instance) => instance,
                None => hex(&random::<16>()?),
            },
            ids: match Some(text("ids")).filter(|t| t.len() == 64 && unhex(t).is_some()) {
                Some(ids) => ids,
                None => hex(&random::<32>()?),
            },
            public_key: hex(public),
            hubid: hex(&sum.as_ref()[..8]),
            key,
            name: crate::pairing::clean(&text("name")),
            lan_pairing: read["lan_pairing"].as_bool().unwrap_or(true),
            reconnect_known: read["reconnect_known"].as_bool().unwrap_or(true),
            known: KnownDevices::read(&read["known_devices"]),
            port: read["port"].as_u64().and_then(|port| port.try_into().ok()),
            file,
        };
        // Looked at, a hub leaves nothing behind: the first is written when
        // it is turned on.
        if !read.is_null() && made.kept() != read {
            made.save()?;
        }
        Ok(made)
    }

    fn kept(&self) -> Value {
        json!({
            "phone": self.phone,
            "token": self.token,
            "token_version": self.token_version,
            "old_tokens": self.old_tokens,
            "hub_instance": self.instance,
            "key": hex(&self.key),
            "ids": self.ids,
            "name": self.name,
            "lan_pairing": self.lan_pairing,
            "reconnect_known": self.reconnect_known,
            "known_devices": self.known.kept(),
            "port": self.port,
        })
    }

    pub fn save(&self) -> Result<(), String> {
        let said = |error: std::io::Error| format!("{}: {error}", self.file.display());
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).map_err(said)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.kept()).map_err(|error| error.to_string())?;
        write_whole(&self.file, &bytes, true).map_err(said)
    }

    /// Another link: whoever has the one before is out.
    pub fn new_link(&mut self) -> Result<(), String> {
        let token = new_token()?;
        self.old_tokens
            .insert(0, std::mem::replace(&mut self.token, token));
        self.old_tokens.truncate(OLD_LINKS);
        self.token_version += 1;
        self.save()
    }

    /// Its key pair, for what is signed as this hub.
    pub fn pair(&self) -> Option<Ed25519KeyPair> {
        Ed25519KeyPair::from_pkcs8(&self.key).ok()
    }

    /// The name it goes by (RemoteHub.cpp `hub_name`).
    pub fn shown_name(&self, host: &str) -> String {
        if self.name.is_empty() {
            format!("EdgeSlicer on {host}")
        } else {
            self.name.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_stays_itself_and_a_new_link_shuts_out_the_old() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = Settings::open(folder.path()).unwrap();
        assert!(!first.phone, "off until it is turned on");
        assert!(is_token(&first.token) && first.token.len() == TOKEN);
        assert_eq!((first.hubid.len(), first.instance.len()), (16, 32));
        assert_eq!(first.token_version, 1);
        assert!(!folder.path().join("settings.json").exists());
        first.save().unwrap();
        let again = Settings::open(folder.path()).unwrap();
        assert_eq!(
            (&again.token, &again.instance, &again.hubid),
            (&first.token, &first.instance, &first.hubid)
        );
        let before = first.token.clone();
        for _ in 0..5 {
            first.new_link().unwrap();
        }
        let again = Settings::open(folder.path()).unwrap();
        assert_ne!(again.token, before);
        assert_eq!((again.token_version, again.old_tokens.len()), (6, 3));
        assert_eq!(again.instance, first.instance);
        assert_eq!((again.ids.len(), &again.ids), (64, &first.ids));
        assert_eq!(again.shown_name("shed"), "EdgeSlicer on shed");
    }

    #[test]
    fn a_file_that_is_not_the_hubs_is_said_and_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        std::fs::write(&file, "half a fi").unwrap();
        assert!(Settings::open(folder.path()).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "half a fi");
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_may_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        Settings::open(folder.path()).unwrap().save().unwrap();
        let file = folder.path().join("settings.json");
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
