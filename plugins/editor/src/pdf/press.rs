//! Drawing pages, and reading their text, away from the window's own thread.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use hayro::hayro_interpret::{InterpreterCache, InterpreterSettings};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

use super::paper::{Leaf, Source};
use super::read::{Index, Text};

/// How many threads draw. Each knows the fonts it has seen.
const THREADS: usize = 2;
/// After so many pages a thread forgets what it knows of the file, as that is never let go of otherwise.
const FORGET: usize = 24;

/// Which picture of a page: the page ([`super::paper::Leaf::rev`]), how many pixels a thousand points are, and the part of
/// it that is drawn: left, top, width and height in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shot {
    pub rev: u64,
    pub scale: u32,
    pub area: (u32, u32, u32, u32),
}

pub enum Job {
    Draw(Shot, Source),
    Read(u64, Source),
}

pub enum Done {
    /// The pixels: blue, green, red and one more.
    Drawn(Shot, Vec<u8>),
    Read(u64, Text, Index),
    Failed(Key),
    Unavailable,
}

struct Queue {
    jobs: VecDeque<Job>,
    /// What the threads are doing.
    busy: Vec<Option<Key>>,
    failed: HashSet<Key>,
    over: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Draw(Shot),
    Read(u64),
}

impl Job {
    fn key(&self) -> Key {
        match self {
            Job::Draw(shot, _) => Key::Draw(*shot),
            Job::Read(rev, _) => Key::Read(*rev),
        }
    }
}

struct Shared {
    queue: Mutex<Queue>,
    more: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Press(Arc<Shared>);

impl Press {
    /// Begins to work. `done` is called from the threads.
    pub fn new(file: Arc<Pdf>, done: impl Fn(Done) + Send + Sync + 'static) -> Press {
        Self::start(file, done, |work| {
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(work)
                .is_ok()
        })
    }

    fn start(
        file: Arc<Pdf>,
        done: impl Fn(Done) + Send + Sync + 'static,
        mut spawn: impl FnMut(Box<dyn FnOnce() + Send>) -> bool,
    ) -> Press {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                jobs: VecDeque::new(),
                busy: Vec::new(),
                failed: HashSet::new(),
                over: false,
            }),
            more: Condvar::new(),
        });
        let done = Arc::new(done);
        for _ in 0..THREADS {
            let nth = shared.lock().busy.len();
            let (worker, file, done) = (shared.clone(), file.clone(), done.clone());
            let work = move || {
                while !run(nth, &worker, &file, &*done) {}
            };
            if spawn(Box::new(work)) {
                shared.lock().busy.push(None);
            }
        }
        if shared.lock().busy.is_empty() {
            done(Done::Unavailable);
        }
        Press(shared)
    }

    pub fn can_search(&self, pages: &[Leaf]) -> bool {
        let queue = self.0.lock();
        !queue.busy.is_empty()
            && (queue.failed.is_empty()
                || !pages
                    .iter()
                    .any(|p| queue.failed.contains(&Key::Read(p.rev))))
    }

    /// Says what is wanted now, the most urgent first. What was wanted before and has not begun is left.
    pub fn want(&self, jobs: Vec<Job>) {
        let mut queue = self.0.lock();
        if queue.busy.is_empty() {
            return;
        }
        // What is asked for twice is done once.
        let mut known: HashSet<Key> = queue.busy.iter().flatten().copied().collect();
        let new = jobs
            .into_iter()
            .filter(|j| !queue.failed.contains(&j.key()) && known.insert(j.key()));
        queue.jobs = new.collect();
        drop(queue);
        self.0.more.notify_all();
    }
}

impl Drop for Press {
    fn drop(&mut self) {
        self.0.lock().over = true;
        self.0.more.notify_all();
    }
}

/// Works for a while. True when it is over.
fn run(nth: usize, shared: &Shared, file: &Pdf, done: &dyn Fn(Done)) -> bool {
    let cache = RenderCache::new();
    let read = InterpreterCache::new();
    for _ in 0..FORGET {
        let job = {
            let mut queue = shared.lock();
            loop {
                if queue.over {
                    return true;
                }
                if let Some(job) = queue.jobs.pop_front() {
                    queue.busy[nth] = Some(job.key());
                    break job;
                }
                queue = shared
                    .more
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // A file may be made in a way nobody thought of. It must not take the program with it.
        let work = std::panic::AssertUnwindSafe(|| match &job {
            Job::Draw(shot, Source::File(n)) => {
                Done::Drawn(*shot, draw(&file.pages()[*n], &cache, *shot))
            }
            Job::Draw(shot, Source::Own(own)) => {
                Done::Drawn(*shot, draw(&own.pages()[0], &RenderCache::new(), *shot))
            }
            Job::Read(rev, source) => {
                let text = match source {
                    Source::File(n) => Text::with(&file.pages()[*n], &read),
                    Source::Own(own) => Text::of(&own.pages()[0]),
                };
                let index = text.index();
                Done::Read(*rev, text, index)
            }
        });
        let made = std::panic::catch_unwind(work).unwrap_or_else(|_| {
            shared.lock().failed.insert(job.key());
            Done::Failed(job.key())
        });
        let failed = matches!(made, Done::Failed(_));
        done(made);
        shared.lock().busy[nth] = None;
        if failed {
            // Discard caches that may have been left half updated.
            return false;
        }
    }
    false
}

/// Draws a part of a page on white.
fn draw<'a>(page: &'a Page<'a>, cache: &RenderCache<'a>, shot: Shot) -> Vec<u8> {
    let scale = f64::from(shot.scale) / 1000.;
    let (x, y, w, h) = shot.area;
    let view = Affine::new(page.initial_transform(true).as_coeffs());
    let to = Affine::translate((-f64::from(x), -f64::from(y))) * Affine::scale(scale) * view;
    let mut context = RenderContext::new(w as u16, h as u16);
    let (how, with) = (InterpreterSettings::default(), RenderSettings::default());
    hayro::render_into(page, cache, &how, &with, &mut context, to);
    context.flush();
    let mut pixels = Pixmap::new(w as u16, h as u16);
    let settings = RasterizerSettings {
        target_init: TargetInit::Clear(WHITE),
        ..Default::default()
    };
    context.render_with(&mut pixels, &mut Resources::default(), settings);
    let mut out = pixels.take_rgba8(ImageAlphaType::AlphaPremultiplied);
    for pixel in out.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::pdf::{tests::sample, Paper};

    #[test]
    fn draws_opaque_bgra_on_white() {
        let paper = Paper::open(sample(&["1 0 0 rg 0 0 10 10 re f"], 0)).unwrap();
        let shot = Shot {
            rev: paper.leaves()[0].rev,
            scale: 1000,
            area: (9, 295, 2, 1),
        };
        let pixels = draw(&paper.file().pages()[0], &RenderCache::new(), shot);
        assert_eq!(pixels, [0, 0, 255, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn no_workers_reports_failure_and_never_queues_jobs() {
        let paper = Paper::open(sample(&[""], 0)).unwrap();
        let (tx, rx) = mpsc::channel();
        let press = Press::start(paper.file(), move |done| tx.send(done).unwrap(), |_| false);
        assert!(matches!(rx.try_recv(), Ok(Done::Unavailable)));
        press.want(vec![Job::Read(0, Source::File(0))]);
        assert!(press.0.lock().jobs.is_empty());
        assert!(!press.can_search(paper.leaves()));
    }

    #[test]
    fn a_single_worker_reports_panics_and_continues_with_other_pages() {
        let paper = Paper::open(sample(&["", ""], 0)).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut first = true;
        let press = Press::start(
            paper.file(),
            move |done| tx.send(done).unwrap(),
            |work| {
                !std::mem::take(&mut first)
                    && std::thread::Builder::new()
                        .stack_size(16 << 20)
                        .spawn(work)
                        .is_ok()
            },
        );
        let rev = paper.leaves()[0].rev;
        let other = paper.leaves()[1].rev;
        let shot = Shot {
            rev,
            scale: 1000,
            area: (0, 0, 1, 1),
        };
        // Out-of-range source pages panic in both worker paths.
        let bad = || {
            vec![
                Job::Read(rev, Source::File(2)),
                Job::Draw(shot, Source::File(2)),
            ]
        };
        let mut jobs = bad();
        jobs.push(Job::Read(other, Source::File(1)));
        press.want(jobs);
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(next(), Done::Failed(Key::Read(r)) if r == rev));
        assert!(matches!(next(), Done::Failed(Key::Draw(s)) if s == shot));
        assert!(matches!(next(), Done::Read(r, ..) if r == other));
        assert!(!press.can_search(paper.leaves()));
        assert!(press.can_search(&paper.leaves()[1..]));
        press.want(bad());
        assert!(press.0.lock().jobs.is_empty());
    }
}
