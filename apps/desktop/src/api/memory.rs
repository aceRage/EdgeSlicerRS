//! The computer running out of memory while a plate is sliced (PrintBase.hpp
//! `check_memory_guard`, Plater.cpp `reslice`): the person is asked whether
//! to go on, and the slice waits for the answer where it can be stopped,
//! between its stages. Once a slice; a preference turns the question into a
//! notice.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};

use super::{Session, Work, i18n::tr, lock, prefs, whole};

/// Less than this left is low, in bytes (PrintBase.hpp
/// `MEM_GUARD_THRESHOLD`).
const LOW: u64 = 512 * 1024 * 1024;
/// How often it is looked at, and how many times in a row it has to be low,
/// as what the system holds in its caches comes and goes.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 500 });
const IN_A_ROW: u32 = 2;

/// Below how many bytes memory is low: `LOW`, or the megabytes in
/// `EDGE_MEM_GUARD_FORCE_MB`, to see the question on a computer with plenty
/// (the reference's `EDGESLICER_MEM_GUARD_FORCE_MB`).
pub(super) fn floor() -> u64 {
    (std::env::var("EDGE_MEM_GUARD_FORCE_MB").ok())
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|mb| (1..=1 << 40).contains(mb))
        .map_or(LOW, |mb| mb * 1024 * 1024)
}

/// Where the question of one slice stands.
#[derive(Default)]
pub(super) struct Guard(AtomicU8);

impl Guard {
    /// 0 is that nothing was said yet.
    const ASKED: u8 = 1;
    const TOLD: u8 = 2;
    const GOES_ON: u8 = 3;

    fn is(&self, state: u8) -> bool {
        self.0.load(Ordering::Acquire) == state
    }

    /// Whether the slice is to wait for an answer.
    pub(super) fn waits(&self) -> bool {
        self.is(Self::ASKED)
    }

    /// What the page is to say, in the call's language.
    pub(super) fn said(&self) -> Value {
        match self.0.load(Ordering::Acquire) {
            Self::ASKED => json!({
                "title": tr("Memory Usage Warning"),
                "text": format!(
                    "{}\n\n{}\n\n- {}\n- {}",
                    tr("Available system memory is critically low during slicing. Continuing may cause the application to freeze or crash."),
                    tr("Do you want to continue slicing?"),
                    tr("Select \"Yes\" to attempt slicing, but the software may lag or freeze."),
                    tr("Select \"No\" to terminate the slicing task immediately."),
                ),
                "ok": tr("Yes, Continue"),
                "cancel": tr("No, Stop"),
                "again": tr("Don't ask again (only if you choose \"Yes, Continue\")"),
            }),
            Self::TOLD => json!({
                "notice": tr("Memory is low during slicing. Slicing continues, but the slicer may freeze or crash. You can turn the warning back on in Preferences > General."),
            }),
            _ => Value::Null,
        }
    }
}

/// Looks at the memory left until the slice is over, or has been asked
/// about. Where it cannot be read, nothing is ever said.
pub(super) fn watch(work: Arc<Work>, floor: u64, asks: bool) {
    std::thread::spawn(move || {
        let mut low = 0;
        while !work.cancel.load(Ordering::Relaxed) && lock(&work.progress).state == "slicing" {
            low = match available() {
                Some(left) if left < floor => low + 1,
                Some(_) => 0,
                None => return,
            };
            if low >= IN_A_ROW {
                let state = if asks { Guard::ASKED } else { Guard::TOLD };
                work.memory.0.store(state, Ordering::Release);
                return;
            }
            std::thread::sleep(EVERY);
        }
    });
}

impl Session {
    /// "Yes, Continue": the slice `run` of the project goes on. With `quiet`
    /// it is not asked again ("No, Stop" is `cancel`, and never keeps that).
    pub(super) fn memory_continue(&self, args: &Value) -> Result<Value, String> {
        let run = whole(args, "run")?;
        {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let work = (project.work.as_ref())
                .filter(|_| project.run == run)
                .filter(|work| work.memory.waits());
            let Some(work) = work else {
                return Ok(Value::Null);
            };
            work.memory.0.store(Guard::GOES_ON, Ordering::Release);
        }
        if args.get("quiet") == Some(&Value::Bool(true)) {
            self.prefs_json(
                "preference_set",
                &json!({ "key": prefs::LOW_MEMORY, "value": false }),
            )?;
        }
        Ok(Value::Null)
    }
}

/// The bytes the system can hand out without pushing others out of memory.
#[cfg(target_os = "macos")]
fn available() -> Option<u64> {
    let said = std::process::Command::new("/usr/bin/vm_stat")
        .output()
        .ok()?;
    of_vm_stat(&String::from_utf8(said.stdout).ok()?)
}

#[cfg(target_os = "linux")]
fn available() -> Option<u64> {
    of_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// Windows says it only through calls this app has no safe way to make.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn available() -> Option<u64> {
    None
}

/// What `vm_stat` counts as free, inactive or purgeable
/// (MemoryGuardPolicy.hpp `macos_available_bytes`; "Pages free" leaves out
/// the speculative ones there).
#[cfg(any(target_os = "macos", test))]
fn of_vm_stat(said: &str) -> Option<u64> {
    let page: u64 = (said.split("page size of ").nth(1)?)
        .split(' ')
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> Option<u64> {
        let line = said.lines().find(|line| line.starts_with(name))?;
        let (_, count) = line.rsplit_once(':')?;
        count.trim().trim_end_matches('.').parse().ok()
    };
    let free = pages("Pages free:")? + pages("Pages speculative:").unwrap_or(0);
    let soon = pages("Pages inactive:")? + pages("Pages purgeable:").unwrap_or(0);
    Some((free + soon) * page)
}

/// The kernel's own estimate, or before 3.14 what it is made of
/// (MemoryGuardPolicy.hpp `meminfo_available_bytes`).
#[cfg(any(target_os = "linux", test))]
fn of_meminfo(said: &str) -> Option<u64> {
    let of = |name: &str| -> Option<u64> {
        let line = said.lines().find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    let parts = ["MemFree:", "Buffers:", "Cached:", "SReclaimable:"];
    let kb = of("MemAvailable:").or_else(|| {
        let known: Vec<u64> = parts.into_iter().filter_map(of).collect();
        (!known.is_empty()).then(|| known.iter().sum())
    })?;
    Some(kb * 1024)
}

#[cfg(test)]
mod tests;
