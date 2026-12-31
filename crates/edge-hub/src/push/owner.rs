//! Which hub on this computer tells the phones of a printer
//! (HubPushOwner.hpp). Two hubs may watch the same one, the C++
//! application's and this, or two of these: then the first that has
//! something to tell of it does so for as long as it runs, and the other
//! only lists what happened. The claim is a locked file in the system's
//! folder for passing files, which the system lets go with the program.

use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
};

use ring::digest;

use crate::settings::hex;

pub struct Owner {
    folder: PathBuf,
    held: HashMap<String, File>,
}

/// The name for a machine the C++ hub knows by the same id, so that the two
/// see each other's claims (`HubPushOwner::file_name`).
pub fn shared(id: &str) -> String {
    let plain = |c: u8| match c {
        b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'_' => char::from(c),
        _ => '_',
    };
    let safe: String = id.bytes().map(plain).take(64).collect();
    let sum = id.bytes().fold(0x1465_0fb0_739d_0383_u64, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(1_099_511_628_211)
    });
    format!("printer-{safe}-{sum:016x}.lock")
}

/// The name for one only hubs of this kind claim, known by its address,
/// which the name does not tell.
pub fn by_address(address: &str) -> String {
    let sum = digest::digest(&digest::SHA256, address.to_ascii_lowercase().as_bytes());
    format!("address-{}.lock", hex(&sum.as_ref()[..16]))
}

impl Owner {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            held: HashMap::new(),
        }
    }

    /// The folder every hub on this computer looks in.
    pub fn usual() -> PathBuf {
        std::env::temp_dir().join("EdgeSlicer-push-owner")
    }

    /// Whether this hub tells of the printer: it does already, or nobody
    /// else does. A folder that cannot be used silences nobody.
    pub fn claim(&mut self, name: &str) -> bool {
        if name.is_empty() || self.held.contains_key(name) {
            return true;
        }
        match lock(&self.folder, name) {
            Ok(Some(file)) => {
                self.held.insert(name.to_owned(), file);
                true
            }
            Ok(None) => false,
            Err(_) => true,
        }
    }

    pub fn release(&mut self) {
        self.held.clear();
    }
}

/// The file, locked; none when another program has it.
fn lock(folder: &Path, name: &str) -> std::io::Result<Option<File>> {
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    let file = options.open(folder.join(name))?;
    Ok(take(&file)?.then_some(file))
}

/// Boost's `file_lock` is a record lock here, which the locks of the
/// standard library do not see.
#[cfg(unix)]
fn take(file: &File) -> std::io::Result<bool> {
    use nix::{errno::Errno, fcntl, libc};
    let whole = libc::flock {
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    match fcntl::fcntl(file, fcntl::FcntlArg::F_SETLK(&whole)) {
        Ok(_) => Ok(true),
        Err(Errno::EACCES | Errno::EAGAIN) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(unix))]
fn take(file: &File) -> std::io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}
