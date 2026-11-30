//! A few threads that draw pages to pixels.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

use falx::colour::Palette;
use falx::render;

use crate::load::Loaded;
use crate::timing;
use crate::wake::Wake;

/// Which picture of a page: the one in the column, or the one in the
/// sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Page(usize),
    Thumb(usize),
}

/// A page drawn at a scale, for the load of `generation`.
pub struct Drawing {
    pub generation: u64,
    pub slot: Slot,
    pub scale: f32,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

struct Request {
    loaded: Arc<Loaded>,
    generation: u64,
    slot: Slot,
    scale: f32,
}

/// The requests waiting for a thread, oldest first.
#[derive(Default)]
struct Queue {
    waiting: Mutex<(VecDeque<Request>, bool)>,
    arrived: Condvar,
}

impl Queue {
    fn push(&self, request: Request) {
        self.waiting.lock().unwrap().0.push_back(request);
        self.arrived.notify_one();
    }

    fn clear(&self) {
        self.waiting.lock().unwrap().0.clear();
    }

    /// The oldest request, or `None` once the queue is closed.
    fn pop(&self) -> Option<Request> {
        let mut waiting = self.waiting.lock().unwrap();
        loop {
            if waiting.1 {
                return None;
            }
            if let Some(request) = waiting.0.pop_front() {
                return Some(request);
            }
            waiting = self.arrived.wait(waiting).unwrap();
        }
    }

    fn close(&self) {
        self.waiting.lock().unwrap().1 = true;
        self.arrived.notify_all();
    }
}

/// What the window has asked for and not yet received.
#[derive(Default)]
struct Asked {
    generation: u64,
    scales: HashMap<Slot, f32>,
}

impl Asked {
    /// Start a new generation, which forgets every earlier request.
    fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.scales.clear();
        self.generation
    }

    /// Whether a request for `slot` at `scale` is new, and so should be
    /// queued. One already asked for at nearly that scale is not.
    fn ask(&mut self, slot: Slot, scale: f32) -> bool {
        match self.scales.get(&slot) {
            Some(&asked) if !scale_is_stale(asked, scale) => false,
            _ => {
                self.scales.insert(slot, scale);
                true
            }
        }
    }

    fn forget(&mut self, slot: Slot) {
        self.scales.remove(&slot);
    }

    fn is_empty(&self) -> bool {
        self.scales.is_empty()
    }

    /// Whether a drawing is still the one asked for. If so, it is no
    /// longer outstanding.
    fn accept(&mut self, generation: u64, slot: Slot, scale: f32) -> bool {
        let wanted = generation == self.generation && self.scales.get(&slot) == Some(&scale);
        if wanted {
            self.scales.remove(&slot);
        }
        wanted
    }
}

/// Whether pages drawn at scale `drawn` are too far from `wanted` to show.
pub fn scale_is_stale(drawn: f32, wanted: f32) -> bool {
    (drawn - wanted).abs() > 0.005 * wanted
}

pub struct Rasters {
    queue: Arc<Queue>,
    /// The generation the threads draw for. A request of an earlier one
    /// is skipped.
    current: Arc<AtomicU64>,
    done: Receiver<Drawing>,
    asked: Asked,
}

impl Rasters {
    /// Start `threads` threads, which draw in `palette`. They call `wake`
    /// after each page.
    pub fn start(wake: Wake, threads: usize, palette: Palette) -> Rasters {
        let queue = Arc::new(Queue::default());
        let current = Arc::new(AtomicU64::new(0));
        let (tx, done) = channel();
        for _ in 0..threads {
            let (queue, current, tx, wake) =
                (queue.clone(), current.clone(), tx.clone(), wake.clone());
            thread::spawn(move || {
                while let Some(request) = queue.pop() {
                    if request.generation != current.load(Ordering::Relaxed) {
                        continue;
                    }
                    let start = Instant::now();
                    let (width, height, rgba) = draw(&request, palette);
                    if timing::on() {
                        let took = start.elapsed().as_secs_f64() * 1e3;
                        eprintln!(
                            "raster {:?} at {:.2}: {took:.1} ms",
                            request.slot, request.scale
                        );
                    }
                    let drawing = Drawing {
                        generation: request.generation,
                        slot: request.slot,
                        scale: request.scale,
                        width,
                        height,
                        rgba,
                    };
                    if tx.send(drawing).is_err() {
                        return;
                    }
                    wake();
                }
            });
        }
        Rasters {
            queue,
            current,
            done,
            asked: Asked::default(),
        }
    }

    /// Drop every request and result of the loads before this one.
    pub fn begin(&mut self) {
        let generation = self.asked.begin();
        self.current.store(generation, Ordering::Relaxed);
        self.queue.clear();
    }

    /// Ask for `slot` of `loaded` drawn at `scale`, unless that is already
    /// asked for.
    pub fn ask(&mut self, loaded: &Arc<Loaded>, slot: Slot, scale: f32) {
        if self.asked.ask(slot, scale) {
            self.queue.push(Request {
                loaded: loaded.clone(),
                generation: self.asked.generation,
                slot,
                scale,
            });
        }
    }

    /// Stop wanting `slot`: a result for it that arrives is dropped.
    pub fn forget(&mut self, slot: Slot) {
        self.asked.forget(slot);
    }

    /// Whether a page asked for is not yet drawn.
    pub fn pending(&self) -> bool {
        !self.asked.is_empty()
    }

    /// The pages drawn since the last call that are still wanted.
    pub fn finished(&mut self) -> Vec<Drawing> {
        let drawings: Vec<Drawing> = self.done.try_iter().collect();
        drawings
            .into_iter()
            .filter(|d| self.asked.accept(d.generation, d.slot, d.scale))
            .collect()
    }
}

impl Drop for Rasters {
    fn drop(&mut self) {
        self.queue.close();
    }
}

fn draw(request: &Request, palette: Palette) -> (usize, usize, Vec<u8>) {
    let loaded = &request.loaded;
    let (Slot::Page(k) | Slot::Thumb(k)) = request.slot;
    let raster = render::raster(
        &loaded.pages[k],
        &loaded.fonts,
        &loaded.images,
        palette,
        request.scale,
    );
    (raster.width as usize, raster.height as usize, raster.rgba)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn small_scale_drift_is_not_stale() {
        assert!(!scale_is_stale(2.0, 2.0));
        assert!(!scale_is_stale(2.0, 2.005));
        assert!(scale_is_stale(2.0, 2.5));
        assert!(scale_is_stale(0.0, 2.0));
    }

    #[test]
    fn a_request_is_queued_once() {
        let mut asked = Asked::default();
        asked.begin();
        assert!(asked.ask(Slot::Page(3), 2.0));
        assert!(!asked.ask(Slot::Page(3), 2.0));
        assert!(!asked.ask(Slot::Page(3), 2.005));
        assert!(asked.ask(Slot::Thumb(3), 2.0));
        assert!(asked.ask(Slot::Page(3), 4.0));
    }

    #[test]
    fn a_result_of_an_old_generation_or_scale_is_dropped() {
        let mut asked = Asked::default();
        let first = asked.begin();
        asked.ask(Slot::Page(0), 2.0);
        asked.ask(Slot::Page(1), 2.0);
        asked.ask(Slot::Page(2), 2.0);
        asked.ask(Slot::Page(1), 3.0);
        asked.forget(Slot::Page(2));
        // asked again at 3.0, so the first answer at 2.0 is out of date
        assert!(!asked.accept(first, Slot::Page(1), 2.0));
        assert!(asked.accept(first, Slot::Page(1), 3.0));
        assert!(!asked.accept(first, Slot::Page(2), 2.0));
        let second = asked.begin();
        assert!(!asked.accept(first, Slot::Page(0), 2.0));
        assert!(asked.ask(Slot::Page(0), 2.0));
        assert!(asked.accept(second, Slot::Page(0), 2.0));
        // an accepted result is no longer outstanding
        assert!(asked.ask(Slot::Page(0), 2.0));
    }

    #[test]
    fn the_threads_draw_a_page() {
        let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let source = crate::load::read(&examples.join("figures.falx"))
            .ok()
            .unwrap();
        let mut cache = crate::load::ImageCache::default();
        let loaded = crate::load::load(&source, &examples, &mut cache)
            .ok()
            .unwrap();
        let loaded = Arc::new(loaded);
        let mut rasters = Rasters::start(Arc::new(|| {}), 2, Palette::default());
        rasters.begin();
        rasters.ask(&loaded, Slot::Page(0), 1.0);
        rasters.ask(&loaded, Slot::Page(0), 1.0);
        rasters.ask(&loaded, Slot::Thumb(0), 0.5);
        assert!(rasters.pending());
        let mut drawings = Vec::new();
        while drawings.len() < 2 {
            thread::sleep(Duration::from_millis(5));
            drawings.extend(rasters.finished());
        }
        let page = drawings.iter().find(|d| d.slot == Slot::Page(0)).unwrap();
        assert_eq!(page.width, (loaded.pages[0].width).ceil() as usize);
        assert!(!rasters.pending());
        thread::sleep(Duration::from_millis(50));
        assert!(rasters.finished().is_empty());
    }
}
