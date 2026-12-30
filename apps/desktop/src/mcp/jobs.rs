//! The calls that change something, each on a thread of its own, so that
//! one that takes long answers with a job to wait for and goes on
//! (JobRegistry.cpp).

use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Fail, Reply};

/// How many ended jobs keep their answer.
const KEPT: usize = 64;

type Outcome = Result<Reply, Fail>;

/// What a tool sees of the call it runs for.
#[derive(Clone)]
pub struct Job {
    /// Empty for a call that is no job.
    pub id: String,
    stop: Arc<AtomicBool>,
}

impl Job {
    pub fn none() -> Self {
        Self {
            id: String::new(),
            stop: Arc::default(),
        }
    }

    /// Whether `job_cancel` asked it to stop.
    #[allow(dead_code, reason = "asked by the tools that slice, which come next")]
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

struct Kept {
    job: Job,
    tool: &'static str,
    since: Instant,
    /// It slices or lays out: no other change goes beside it.
    operation: bool,
    outcome: Option<Outcome>,
}

#[derive(Default)]
struct Held {
    jobs: Vec<Kept>,
    next: u64,
}

#[derive(Default)]
pub struct Jobs {
    held: Mutex<Held>,
    ended: Condvar,
}

impl Jobs {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self, tool: &'static str) -> Job {
        let mut held = self.lock();
        held.next += 1;
        let job = Job {
            id: format!("j{}", held.next),
            stop: Arc::default(),
        };
        // The oldest that ended goes.
        let ended = held
            .jobs
            .iter()
            .filter(|kept| kept.outcome.is_some())
            .count();
        if ended >= KEPT
            && let Some(at) = held.jobs.iter().position(|kept| kept.outcome.is_some())
        {
            held.jobs.remove(at);
        }
        held.jobs.push(Kept {
            job: job.clone(),
            tool,
            since: Instant::now(),
            operation: false,
            outcome: None,
        });
        job
    }

    pub fn finish(&self, id: &str, outcome: Outcome) {
        if let Some(kept) = self.lock().jobs.iter_mut().find(|kept| kept.job.id == id) {
            kept.operation = false;
            kept.outcome = Some(outcome);
        }
        self.ended.notify_all();
    }

    /// The job, unless `own`, whose operation holds the project.
    pub fn operation(&self, own: &str) -> Option<String> {
        (self.lock().jobs.iter())
            .find(|kept| kept.operation && kept.job.id != own)
            .map(|kept| kept.job.id.clone())
    }

    /// Takes the project for `job` until it ends; else which job has it.
    pub fn hold(&self, job: &Job) -> Result<(), String> {
        let mut held = self.lock();
        if let Some(other) = (held.jobs.iter()).find(|kept| kept.operation && kept.job.id != job.id)
        {
            return Err(other.job.id.clone());
        }
        if let Some(kept) = held.jobs.iter_mut().find(|kept| kept.job.id == job.id) {
            kept.operation = true;
        }
        Ok(())
    }

    /// Asks the job that holds the project to stop, or `id` alone.
    pub fn stop(&self, id: Option<&str>) -> Option<String> {
        let held = self.lock();
        let kept = (held.jobs.iter())
            .find(|kept| kept.operation && id.is_none_or(|id| kept.job.id == id))?;
        kept.job.stop.store(true, Ordering::Relaxed);
        Some(kept.job.id.clone())
    }

    pub fn running(&self) -> Vec<String> {
        (self.lock().jobs.iter())
            .filter(|kept| kept.outcome.is_none())
            .map(|kept| kept.job.id.clone())
            .collect()
    }

    /// Its answer, once it ended; None when it has not `within` that time;
    /// an error when there is no such job.
    pub fn wait(&self, id: &str, within: Duration) -> Result<Option<Outcome>, ()> {
        let until = Instant::now() + within;
        let mut held = self.lock();
        loop {
            let kept = held.jobs.iter().find(|kept| kept.job.id == id).ok_or(())?;
            if let Some(outcome) = &kept.outcome {
                return Ok(Some(outcome.clone()));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            held = (self.ended.wait_timeout(held, left))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Value> {
        (self.lock().jobs.iter().rev())
            .map(|kept| {
                json!({
                    "id": kept.job.id,
                    "tool": kept.tool,
                    "state": match &kept.outcome {
                        None => "running",
                        Some(Ok(_)) => "done",
                        Some(Err(_)) => "failed",
                    },
                    "age_ms": kept.since.elapsed().as_millis() as u64,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_operation_at_a_time_and_answers_kept() {
        let jobs = Jobs::default();
        let (a, b) = (jobs.start("one"), jobs.start("two"));
        assert_eq!(jobs.hold(&a), Ok(()));
        assert_eq!(jobs.hold(&b), Err(a.id.clone()));
        assert_eq!(jobs.operation(&a.id), None);
        assert_eq!(jobs.operation(&b.id), Some(a.id.clone()));
        assert_eq!(jobs.stop(Some(&b.id)), None);
        assert_eq!(jobs.stop(None), Some(a.id.clone()));
        assert!(a.stopped() && !b.stopped());
        assert!(matches!(
            jobs.wait(&a.id, Duration::from_millis(5)),
            Ok(None)
        ));
        jobs.finish(&a.id, Ok(json!({ "ok": true }).into()));
        let answer = jobs.wait(&a.id, Duration::ZERO).unwrap().unwrap().unwrap();
        assert_eq!(answer.data["ok"], true);
        assert_eq!(jobs.hold(&b), Ok(()));
        assert_eq!(jobs.running(), std::slice::from_ref(&b.id));
        assert!(jobs.wait("j99", Duration::ZERO).is_err());
        let listed = jobs.list();
        assert_eq!(listed[0]["id"], json!(b.id));
        assert_eq!(listed[1]["state"], "done");
    }
}
