//! The file timed as its firmware will run it. Planning a file's moves again
//! is a good part of writing it, and goes from its first line to its last; so
//! it is done beside the writing, on a thread of its own that is handed the
//! layers as they are done.

use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;

use edge_time::{Limits, Model};

/// How many layers may wait to be timed: they are timed several times as fast
/// as they are written.
const WAITING: usize = 64;

/// A file's times.
pub(crate) struct Timed {
    pub(crate) model: Model,
    /// The seconds of each line that are moves and waits of the file's own.
    pub(crate) by_line: Vec<f64>,
    /// The seconds gone by the end of each line.
    pub(crate) elapsed: Vec<f64>,
    /// Where each line ends.
    pub(crate) ends: Vec<usize>,
}

impl Timed {
    fn new<T: AsRef<str>>(pieces: impl Iterator<Item = (T, bool)>, limits: &Limits) -> Self {
        let model = limits.own_model();
        let (mut ends, mut at) = (Vec::new(), 0);
        let pieces = pieces.inspect(|(piece, _)| {
            ends.extend(piece.as_ref().split_inclusive('\n').map(|line| {
                at += line.len();
                at
            }));
        });
        let estimate = edge_time::estimate_pieces(pieces, limits, model);
        Self {
            model,
            by_line: estimate.without_firmware(),
            elapsed: estimate.elapsed(),
            ends,
        }
    }

    /// Of a whole file.
    pub(crate) fn of(text: &str, limits: &Limits) -> Self {
        Self::new(std::iter::once((text, true)), limits)
    }

    /// Seconds gone when the file has been run up to `at`.
    pub(crate) fn gone(&self, at: usize) -> f64 {
        match self.ends.partition_point(|end| *end <= at) {
            0 => 0.0,
            lines => self.elapsed[lines - 1],
        }
    }
}

/// The thread that times a file: it is given the pieces, each with whether it
/// is the last.
struct Beside {
    give: SyncSender<(String, bool)>,
    timed: JoinHandle<Timed>,
}

/// A file being timed while it is written.
pub(crate) struct Timing {
    limits: Limits,
    thread: Option<Beside>,
    /// How much of the file has been handed over.
    given: usize,
}

impl Timing {
    /// On one thread the file is timed once it is all there.
    pub(crate) fn new(limits: Limits) -> Self {
        let thread = (rayon::current_num_threads() > 1).then(|| {
            let (give, take) = sync_channel(WAITING);
            let timed = std::thread::spawn(move || Timed::new(take.into_iter(), &limits));
            Beside { give, timed }
        });
        Self {
            limits,
            thread,
            given: 0,
        }
    }

    /// Hands over what `file` has more than the last time, to the end of its
    /// last line. What has been handed over may not change any more.
    pub(crate) fn more(&mut self, file: &[u8]) {
        let lines = (file[self.given..].iter()).rposition(|byte| *byte == b'\n');
        if let Some(last) = lines {
            self.give(file, self.given + last + 1, false);
        }
    }

    fn give(&mut self, file: &[u8], until: usize, last: bool) {
        let Some(Beside { give, .. }) = &self.thread else {
            return;
        };
        let piece = String::from_utf8(file[self.given..until].to_vec());
        self.given = until;
        // Timed in one go in the end, if it can be, where it cannot be here.
        if !piece.is_ok_and(|piece| give.send((piece, last)).is_ok()) {
            self.thread = None;
        }
    }

    /// The times of `file`, which is all there now.
    pub(crate) fn done(mut self, file: &str) -> Timed {
        if edge_time::may_end(&file[self.given..], &self.limits) {
            self.give(file.as_bytes(), file.len(), true);
        } else {
            self.thread = None;
        }
        let beside = self.thread.and_then(|Beside { give, timed }| {
            drop(give);
            timed.join().ok()
        });
        beside.unwrap_or_else(|| Timed::of(file, &self.limits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Layers of moves of all lengths, the end G-code of a Bambu Lab printer
    /// after them.
    fn file(ends_custom: bool) -> String {
        let mut file = "; FEATURE: Custom\nM400 S2\nG28\nG1 X9 Y9 F9000\n".to_owned();
        for index in 0..300 {
            let x = f64::from(index * 7919 % 250) / 1.7;
            file += &format!("; layer {index}\nG1 X{x:.3} Y{index}.5 F6000\nM400 P100\nG4 P50\n");
        }
        if ends_custom {
            file += "; FEATURE: Custom\n";
        }
        file + "M400 S30\nG1 X0 Y0\nM400 S5"
    }

    fn threads<R: Send>(count: usize, run: impl FnOnce() -> R + Send) -> R {
        (rayon::ThreadPoolBuilder::new().num_threads(count).build())
            .unwrap()
            .install(run)
    }

    #[test]
    fn a_file_is_timed_alike_beside_its_writing_and_after_it() {
        for (flavor, bambu, ends_custom) in [
            (edge_time::Flavor::Klipper, false, true),
            (edge_time::Flavor::Marlin2, false, true),
            (edge_time::Flavor::Marlin2, true, true),
            // Its last tag was handed over long ago: timed in one go.
            (edge_time::Flavor::Marlin2, true, false),
        ] {
            let limits = Limits {
                flavor,
                bambu,
                ..Limits::default()
            };
            let file = file(ends_custom);
            let whole = Timed::of(&file, &limits);
            assert_eq!(whole.ends.len(), whole.elapsed.len());
            assert_eq!(whole.ends.last(), Some(&file.len()));
            for count in [1, 2, 4] {
                // Handed over up to anywhere, in the middle of a line too.
                for step in [97, 1000, file.len()] {
                    let beside = threads(count, || {
                        let mut timing = Timing::new(limits);
                        for until in (step..file.len() - 60).step_by(step) {
                            timing.more(&file.as_bytes()[..until]);
                        }
                        let beside = timing.thread.is_some();
                        assert_eq!(beside, count > 1);
                        timing.done(&file)
                    });
                    assert!(beside.by_line == whole.by_line, "{flavor:?} {bambu} {step}");
                    assert!(beside.elapsed == whole.elapsed && beside.ends == whole.ends);
                }
            }
        }
    }

    #[test]
    fn what_a_bambu_lab_printer_waits_for_after_its_end_is_not_counted() {
        let limits = Limits {
            bambu: true,
            ..Limits::default()
        };
        let seconds = |file: &str| *Timed::of(file, &limits).elapsed.last().unwrap();
        // The start's and the layers' waits count, 32 s, up to the last tag.
        // With none before the end G-code they are all after the first one.
        let (ended, open) = (seconds(&file(true)), seconds(&file(false)));
        assert!((ended - open - 32.0).abs() < 5.0, "{ended} {open}");
        assert_eq!(Timed::of(&file(true), &limits).gone(0), 0.0);
    }
}
