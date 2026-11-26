//! A thread that loads documents, so the window does not wait for the
//! layout of a long one.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

use crate::link::{self, Outgoing};
use crate::load::{Failure, ImageCache, Loaded, load};
use crate::timing;
use crate::wake::Wake;

/// A source to load. Later jobs have larger `id`s.
pub struct Job {
    pub id: u64,
    pub source: String,

    /// The file the source belongs to. Images are read from its folder.
    pub file: Option<PathBuf>,
}

/// The result of a `Job`.
pub struct Done {
    pub id: u64,
    pub source: String,
    pub file: Option<PathBuf>,
    pub outcome: Result<Loaded, Failure>,
}

/// The one job waiting for the thread. A job that arrives while another
/// waits replaces it, because only the newest source is worth loading.
#[derive(Default)]
struct Waiting {
    state: Mutex<State>,
    arrived: Condvar,
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    closed: bool,
}

impl Waiting {
    fn put(&self, job: Job) {
        self.state.lock().unwrap().job = Some(job);
        self.arrived.notify_one();
    }

    /// The waiting job, or `None` once the loader is closed.
    fn take(&self) -> Option<Job> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.closed {
                return None;
            }
            if let Some(job) = state.job.take() {
                return Some(job);
            }
            state = self.arrived.wait(state).unwrap();
        }
    }

    fn is_empty(&self) -> bool {
        self.state.lock().unwrap().job.is_none()
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.arrived.notify_one();
    }
}

pub struct Loader {
    waiting: Arc<Waiting>,
    done: Receiver<Done>,
}

impl Loader {
    /// Start the thread. It calls `wake` when a load finishes. With
    /// `answer`, it also tells the editor on stdout whether the source
    /// has an error, unless a newer job waits.
    pub fn start(wake: Wake, answer: bool) -> Loader {
        let waiting = Arc::new(Waiting::default());
        let (tx, done) = channel();
        let queue = waiting.clone();
        thread::spawn(move || {
            let mut cache = ImageCache::default();
            while let Some(job) = queue.take() {
                let start = Instant::now();
                let dir = job.file.as_deref().and_then(Path::parent);
                let outcome = load(&job.source, dir.unwrap_or(Path::new("")), &mut cache);
                let took = start.elapsed();
                if timing::on() {
                    eprintln!("load {}: {:.1} ms", job.id, took.as_secs_f64() * 1e3);
                }
                if answer && queue.is_empty() {
                    link::send(&match &outcome {
                        Ok(_) => Outgoing::Ok,
                        Err(failure) => Outgoing::Error {
                            offset: failure.offset,
                            message: failure.message.clone(),
                        },
                    });
                }
                let result = Done {
                    id: job.id,
                    source: job.source,
                    file: job.file,
                    outcome,
                };
                if tx.send(result).is_err() {
                    return;
                }
                wake();
            }
        });
        Loader { waiting, done }
    }

    /// Queue `job`, replacing a job that has not started.
    pub fn submit(&self, job: Job) {
        self.waiting.put(job);
    }

    /// A way to queue jobs from another thread.
    pub fn queue(&self) -> Queue {
        Queue(self.waiting.clone())
    }

    /// The loads that finished since the last call, oldest first.
    pub fn finished(&self) -> Vec<Done> {
        self.done.try_iter().collect()
    }
}

/// The loader's queue, held by a thread other than the window's.
pub struct Queue(Arc<Waiting>);

impl Queue {
    /// Queue `job`, replacing a job that has not started.
    pub fn submit(&self, job: Job) {
        self.0.put(job);
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.waiting.close();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn job(id: u64) -> Job {
        Job {
            id,
            source: String::new(),
            file: None,
        }
    }

    #[test]
    fn a_newer_job_replaces_one_that_waits() {
        let waiting = Waiting::default();
        waiting.put(job(1));
        waiting.put(job(2));
        waiting.put(job(3));
        assert_eq!(waiting.take().unwrap().id, 3);
        waiting.close();
        assert!(waiting.take().is_none());
    }

    #[test]
    fn the_thread_answers_a_job_with_its_outcome() {
        let loader = Loader::start(Arc::new(|| {}), false);
        loader.submit(Job {
            id: 7,
            source: "\\nope".into(),
            file: None,
        });
        let mut done = Vec::new();
        while done.is_empty() {
            thread::sleep(Duration::from_millis(5));
            done = loader.finished();
        }
        assert_eq!(done[0].id, 7);
        assert_eq!(done[0].source, "\\nope");
        assert!(done[0].outcome.is_err());
    }
}
