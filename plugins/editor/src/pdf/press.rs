//! Drawing pages, and reading their text, away from the window's own thread.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use hayro::hayro_interpret::{InterpreterCache, InterpreterSettings};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

use super::paper::Source;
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
}

struct Queue {
    jobs: VecDeque<Job>,
    /// What the threads are doing.
    busy: Vec<Option<Key>>,
    over: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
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
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                jobs: VecDeque::new(),
                busy: vec![None; THREADS],
                over: false,
            }),
            more: Condvar::new(),
        });
        let done = Arc::new(done);
        for nth in 0..THREADS {
            let (shared, file, done) = (shared.clone(), file.clone(), done.clone());
            let work = move || {
                while !run(nth, &shared, &file, &*done) {}
            };
            // Without a thread nothing would be shown; there is nothing else to do about it.
            let _ = std::thread::Builder::new().stack_size(16 << 20).spawn(work);
        }
        Press(shared)
    }

    /// Says what is wanted now, the most urgent first. What was wanted before and has not begun is left.
    pub fn want(&self, jobs: Vec<Job>) {
        let mut queue = self.0.lock();
        // What is asked for twice is done once.
        let mut known: HashSet<Key> = queue.busy.iter().flatten().copied().collect();
        let new = jobs.into_iter().filter(|j| known.insert(j.key()));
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
        let made = std::panic::catch_unwind(work).unwrap_or_else(|_| match &job {
            Job::Draw(shot, _) => {
                let size = shot.area.2 as usize * shot.area.3 as usize * 4;
                Done::Drawn(*shot, vec![255; size])
            }
            Job::Read(rev, _) => Done::Read(*rev, Text::default(), Index::default()),
        });
        done(made);
        shared.lock().busy[nth] = None;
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
    let mut out = pixels.data_as_u8_slice().to_vec();
    for pixel in out.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    out
}
