//! Everything the app asks of distill-core runs as a [`Job`] on one worker thread, so no file
//! I/O and no call to the local runtime happens in the frame loop. A screen queues a job with
//! [`State::ask`]; `poll` hands queued jobs to the worker and lands each result on the state.
//!
//! A job is a closure over [`Core`], what it may reach: the home, the local runtime, the
//! schedule installer and the folders a backup could go to. Each screen writes its own jobs in its
//! own module, so adding a screen touches no shared list of requests. Tests run queued jobs in
//! place with [`run_queued`] over a temporary home, the fake runtime and a stand-in installer.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use distill_core::backup::Place;
use distill_core::runtime::LocalRuntime;
use distill_core::{Config, Home};
use rune::Waker;

use crate::State;

/// The schedule that runs `distill tick`. In the app, [`distill_core::setup::install_schedule`]
/// and [`distill_core::schedule::is_installed`]; tests use stand-ins, because installing replaces
/// the live `dev.distill.tick` job whatever `HOME` is.
#[derive(Clone)]
pub struct ScheduleInstaller {
    pub install: Arc<Install>,
    pub installed: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Installs the schedule for a home and config, returning where it was installed.
pub type Install = dyn Fn(&Home, &Config) -> anyhow::Result<PathBuf> + Send + Sync;

/// What a job may reach.
#[derive(Clone)]
pub struct Core {
    pub home: Home,
    pub runtime: LocalRuntime,
    pub schedule: ScheduleInstaller,
    /// The drives and cloud folders on this machine ([`distill_core::backup::places`]); tests
    /// use stand-ins, so what Setup offers does not depend on the machine running them.
    pub places: Arc<dyn Fn() -> Vec<Place> + Send + Sync>,
}

impl Core {
    /// The app's own: a live local model runtime that reloads from `config.toml` when Setup saves,
    /// and the real schedule.
    pub fn system(home: Home) -> Core {
        let runtime = LocalRuntime::live(home.clone());
        Core {
            home,
            runtime,
            schedule: ScheduleInstaller {
                install: Arc::new(distill_core::setup::install_schedule),
                installed: Arc::new(distill_core::schedule::is_installed),
            },
            places: Arc::new(distill_core::backup::places),
        }
    }
}

/// What a finished job does to the state, back on the UI thread.
pub type Land = Box<dyn FnOnce(&mut State) + Send>;

/// One piece of work for the worker, named so tests can see what was asked.
pub struct Job {
    pub what: &'static str,
    /// Runs on its own thread, so a long job (a first backup) holds up no other.
    apart: bool,
    run: Box<dyn FnOnce(&Core) -> Land + Send>,
}

impl Job {
    pub fn new(what: &'static str, run: impl FnOnce(&Core) -> Land + Send + 'static) -> Job {
        Job {
            what,
            apart: false,
            run: Box::new(run),
        }
    }

    /// A job that may take minutes: the worker starts it on a thread of its own and goes on (or
    /// runs it itself when no thread starts). Its work goes through [`caught`], so it lands even
    /// when it panics.
    pub fn apart(what: &'static str, run: impl FnOnce(&Core) -> Land + Send + 'static) -> Job {
        Job {
            apart: true,
            ..Job::new(what, run)
        }
    }

    pub fn run(self, core: &Core) -> Land {
        (self.run)(core)
    }
}

/// The two ends of the worker's channels, held in state while a window runs.
pub struct Link {
    pub jobs: Sender<Job>,
    pub landed: Receiver<Land>,
}

/// Start the worker. Each result wakes the window so `poll` lands it.
pub fn spawn(core: Core, waker: Waker) -> Link {
    let (jobs, job_rx) = channel::<Job>();
    let (land_tx, landed) = channel::<Land>();
    thread::Builder::new()
        .name("distill-app-worker".into())
        .spawn(move || {
            for job in job_rx {
                let job = if job.apart {
                    // Held where both threads reach it: if no thread starts, the worker runs it.
                    let slot = Arc::new(Mutex::new(Some(job)));
                    let (core, land_tx, waker) = (core.clone(), land_tx.clone(), waker.clone());
                    let theirs = slot.clone();
                    let started = thread::Builder::new()
                        .name("distill-app-apart".into())
                        .spawn(move || {
                            let job = theirs.lock().ok().and_then(|mut j| j.take());
                            if let Some(job) = job
                                && land_tx.send(job.run(&core)).is_ok()
                            {
                                waker();
                            }
                        });
                    match started {
                        Ok(_) => continue,
                        Err(_) => match slot.lock().ok().and_then(|mut j| j.take()) {
                            Some(job) => job,
                            None => continue,
                        },
                    }
                } else {
                    job
                };
                if land_tx.send(job.run(&core)).is_err() {
                    break;
                }
                waker();
            }
        })
        .expect("spawn the worker thread");
    Link { jobs, landed }
}

/// Run every queued job in place, and the jobs their results queue, until none is left.
#[cfg(test)]
pub fn run_queued(s: &mut State, core: &Core) -> Vec<&'static str> {
    let mut ran = Vec::new();
    while !s.outbox.is_empty() {
        for job in std::mem::take(&mut s.outbox) {
            ran.push(job.what);
            job.run(core)(s);
        }
    }
    ran
}

/// Run `f`, a job's work, so that it always gives the job something to land: its error as one
/// line, or that it panicked. A job whose landing clears an in-flight marker uses it, so a panic
/// can't leave a button stuck.
pub fn caught<T>(f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r.map_err(line),
        Err(p) => Err(
            match p
                .downcast_ref::<&str>()
                .map(|m| m.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
            {
                Some(m) => format!("it stopped unexpectedly: {m}"),
                None => "it stopped unexpectedly".to_string(),
            },
        ),
    }
}

/// An error as one line for the screen.
pub fn line(e: anyhow::Error) -> String {
    format!("{e:#}")
}
