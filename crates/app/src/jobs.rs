// SPDX-License-Identifier: GPL-3.0-or-later
//! Work that takes longer than a moment: exports, proxies, tracking, analysis. Jobs of one
//! lane run one after the other; what a job found is put into the project on the window's side.

use crate::app::App;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What happens in the window when a job is done.
pub type Finish = Box<dyn FnOnce(&mut App) + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Export,
    Proxy,
    Analysis,
}

pub struct Job {
    pub name: String,
    /// The file it makes, if any.
    pub path: PathBuf,
    pub lane: Lane,
    pub state: Arc<Mutex<JobState>>,
    pub cancel: Arc<AtomicBool>,
}

pub struct JobState {
    pub done: i64,
    pub total: i64,
    /// Something worth knowing about what came out.
    pub note: String,
    pub started: Instant,
    pub result: Option<(Result<(), String>, Duration)>,
    finish: Option<Finish>,
}

/// The job's side: tells how far it is and whether it should stop.
#[derive(Clone)]
pub struct Control {
    state: Arc<Mutex<JobState>>,
    pub cancel: Arc<AtomicBool>,
    ctx: eframe::egui::Context,
}

impl Control {
    #[cfg(test)]
    pub fn test() -> Self {
        let state = JobState { done: 0, total: 1, note: String::new(), started: Instant::now(), result: None, finish: None };
        Self { state: Arc::new(Mutex::new(state)), cancel: Default::default(), ctx: Default::default() }
    }

    pub fn progress(&self, done: i64, total: i64) {
        let mut s = self.state.lock();
        (s.done, s.total) = (done, total.max(1));
        drop(s);
        self.ctx.request_repaint_after(Duration::from_millis(100));
    }

    pub fn note(&self, text: String) {
        self.state.lock().note = text;
    }

    pub fn part(&self, k: f32) {
        self.progress((k * 1000.0) as i64, 1000);
    }

    pub fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

impl Job {
    pub fn is_running(&self) -> bool {
        self.state.lock().result.is_none()
    }
}

impl App {
    /// Starts a job. `work` runs beside the window; the closure it returns runs in it.
    pub fn run_job(
        &mut self,
        name: impl Into<String>,
        path: PathBuf,
        lane: Lane,
        work: impl FnOnce(&Control) -> Result<Finish, String> + Send + 'static,
    ) {
        let state = Arc::new(Mutex::new(JobState { done: 0, total: 1, note: String::new(), started: Instant::now(), result: None, finish: None }));
        let cancel = Arc::new(AtomicBool::new(false));
        let before = self.jobs.iter().rev().find(|j| j.lane == lane).map(|j| j.state.clone());
        self.jobs.push(Job { name: name.into(), path, lane, state: state.clone(), cancel: cancel.clone() });
        let control = Control { state: state.clone(), cancel, ctx: self.ctx.clone() };
        std::thread::spawn(move || {
            while before.as_ref().is_some_and(|b| b.lock().result.is_none()) && !control.stopped() {
                std::thread::sleep(Duration::from_millis(60));
            }
            state.lock().started = Instant::now();
            // A fault in one job must not hold up those that wait for it.
            let guarded = || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&control)));
            let r = if control.stopped() { Err("Cancelled".to_string()) } else { guarded().unwrap_or_else(|_| Err("A fault inside YamAarCut stopped this".into())) };
            let mut s = state.lock();
            let time = s.started.elapsed();
            s.result = Some(match r {
                Ok(f) => {
                    s.finish = Some(f);
                    (Ok(()), time)
                }
                Err(e) => (Err(e), time),
            });
            drop(s);
            control.ctx.request_repaint();
        });
    }

    /// Takes over the results of finished jobs; once per frame.
    pub fn finish_jobs(&mut self) {
        let done: Vec<Finish> = self.jobs.iter().filter_map(|j| j.state.lock().finish.take()).collect();
        done.into_iter().for_each(|f| f(self));
        // Analysis leaves the list when it is done; a failure is told once.
        let mut failed = Vec::new();
        self.jobs.retain(|j| {
            let s = j.state.lock();
            match &s.result {
                Some((r, _)) if j.lane != Lane::Export => {
                    if let Err(e) = r {
                        if e != "Cancelled" {
                            failed.push(format!("{}: {e}", j.name));
                        }
                    }
                    false
                }
                _ => true,
            }
        });
        if let Some(f) = failed.pop() {
            self.complain(f);
        }
    }

    /// Exports that are not finished.
    pub fn busy_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| j.lane == Lane::Export && j.is_running()).count()
    }
}
