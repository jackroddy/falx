//! A thread that loads documents, so the window does not wait for the
//! layout of a long one.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

use crate::link::{Editor, Outgoing};
use crate::load::{Failure, ImageCache, Loaded, load};
use crate::timing;
use crate::wake::Wake;

/// A source to load. Later jobs have larger `id`s.
struct Job {
    id: u64,
    source: String,
    file: Option<PathBuf>,

    /// Whether the editor is told if the source has an error.
    answer: bool,
}

/// The result of a `Job`.
pub struct Done {
    pub id: u64,
    pub source: String,
    pub file: Option<PathBuf>,

    /// Whether the editor sent the source.
    pub from_editor: bool,
    pub outcome: Result<Loaded, Failure>,
}

/// The jobs waiting for the thread, oldest first, at most one to a
/// file. A job that arrives while another of its file waits replaces
/// it, because only the newest source of a file is worth loading.
#[derive(Default)]
struct Waiting {
    state: Mutex<State>,
    arrived: Condvar,
}

#[derive(Default)]
struct State {
    jobs: Vec<Job>,

    /// The `id` of the last job put.
    last: u64,
    closed: bool,
}

impl Waiting {
    /// Put a job for `source`, and answer its `id`.
    fn put(&self, source: String, file: Option<PathBuf>, answer: bool) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.last += 1;
        let id = state.last;

        // the replaced job leaves its place, so the jobs stay in the
        // order of their ids and the newest finishes last
        state.jobs.retain(|job| job.file != file);
        state.jobs.push(Job {
            id,
            source,
            file,
            answer,
        });
        self.arrived.notify_one();
        id
    }

    /// The oldest waiting job, or `None` once the loader is closed.
    fn take(&self) -> Option<Job> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.closed {
                return None;
            }
            if !state.jobs.is_empty() {
                return Some(state.jobs.remove(0));
            }
            state = self.arrived.wait(state).unwrap();
        }
    }

    /// The `id` of the last job put.
    fn last(&self) -> u64 {
        self.state.lock().unwrap().last
    }

    /// Whether a job of the editor's waits.
    fn editor_waits(&self) -> bool {
        self.state.lock().unwrap().jobs.iter().any(|job| job.answer)
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.arrived.notify_one();
    }
}

pub struct Loader {
    waiting: Arc<Waiting>,
    done: Receiver<Done>,

    /// The `id` of the newest load that finished.
    newest_done: u64,
}

impl Loader {
    /// Start the thread. It calls `wake` when a load finishes. For a
    /// job queued to be answered, it also tells `editor` whether the
    /// source has an error, unless a newer job of the editor's waits.
    pub fn start(wake: Wake, editor: Editor) -> Loader {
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
                if job.answer && !queue.editor_waits() {
                    editor.send(&match &outcome {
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
                    from_editor: job.answer,
                    outcome,
                };
                if tx.send(result).is_err() {
                    return;
                }
                wake();
            }
        });
        Loader {
            waiting,
            done,
            newest_done: 0,
        }
    }

    /// Queue `source` of `file`, replacing a job of that file that has
    /// not started, and answer the job's `id`. Images are read from the
    /// file's folder.
    pub fn submit(&self, source: String, file: Option<PathBuf>) -> u64 {
        self.waiting.put(source, file, false)
    }

    /// A way to queue jobs from another thread.
    pub fn queue(&self) -> Queue {
        Queue(self.waiting.clone())
    }

    /// The loads that finished since the last call, oldest first.
    pub fn finished(&mut self) -> Vec<Done> {
        let done: Vec<Done> = self.done.try_iter().collect();
        if let Some(newest) = done.last() {
            self.newest_done = newest.id;
        }
        done
    }

    /// Whether a job waits or loads now.
    pub fn pending(&self) -> bool {
        // a job that a newer one replaced never finishes, so the
        // newest job's finishing is what ends the work
        self.waiting.last() > self.newest_done
    }
}

/// The loader's queue, held by a thread other than the window's.
pub struct Queue(Arc<Waiting>);

impl Queue {
    /// Queue the editor's `source` of `file`, replacing a job of that
    /// file that has not started. The loader tells the editor whether
    /// it has an error.
    pub fn submit(&self, source: String, file: Option<PathBuf>) {
        self.0.put(source, file, true);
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

    #[test]
    fn a_newer_job_replaces_one_that_waits() {
        let waiting = Waiting::default();
        for _ in 0..3 {
            waiting.put(String::new(), None, false);
        }
        assert_eq!(waiting.take().unwrap().id, 3);
        waiting.close();
        assert!(waiting.take().is_none());
    }

    #[test]
    fn a_job_of_another_file_waits_beside_it_in_order() {
        let waiting = Waiting::default();
        let (a, b) = (
            Some(PathBuf::from("/a.falx")),
            Some(PathBuf::from("/b.falx")),
        );
        waiting.put(String::new(), a.clone(), false);
        waiting.put(String::new(), b.clone(), true);
        waiting.put(String::new(), a.clone(), false);
        assert!(waiting.editor_waits());
        let first = waiting.take().unwrap();
        assert_eq!((first.id, first.file), (2, b));
        assert!(!waiting.editor_waits());
        let second = waiting.take().unwrap();
        assert_eq!((second.id, second.file), (3, a));
    }

    #[test]
    fn the_thread_answers_a_job_with_its_outcome() {
        let mut loader = Loader::start(Arc::new(|| {}), Editor::default());
        let id = loader.submit("\\nope".into(), None);
        assert!(loader.pending());
        let mut done = Vec::new();
        while done.is_empty() {
            thread::sleep(Duration::from_millis(5));
            done = loader.finished();
        }
        assert_eq!(done[0].id, id);
        assert_eq!(done[0].source, "\\nope");
        assert!(done[0].outcome.is_err());
        assert!(!loader.pending());
    }
}
