//! The work: a few threads that read, compress and write, so that the panel answers while they do. Each result is written as
//! soon as it is there and is let go then; what is held is what is being worked on.

use std::io::ErrorKind;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lang::{tr, trf, Spoken, Text};
use tinyimg_core::{size_text, Error, Format, Outcome, Probe, Unsupported};

use crate::desktop::Desktop;
use crate::files::{self, Known, Placed};
use crate::settings::Job;
use crate::state::{Entry, Look, Phase, State, Task, MAX_FILE_BYTES};

/// Pixels worked on at the same time: one of the largest pictures there may be, or many small ones. An encoder holds up
/// to sixteen bytes for each.
const MAX_PIXELS_AT_ONCE: u64 = tinyimg_core::MAX_PIXELS * 3 / 2;
const MAX_THREADS: usize = 8;
/// The least time between two trees while the work goes on.
const FRAME: Duration = Duration::from_millis(60);

/// The part of a picture shown before and after, in pixels: at a scale of 100 % half the panel's width and a picture's
/// height there, and never made smaller on a finer screen.
const LOOK: (u32, u32) = (300, 160);

fn pixels(probe: Probe) -> u64 {
    u64::from(probe.width) * u64::from(probe.height)
}

/// Compare decodes one input at a time and keeps the right crop for the left. Either file may have changed on disk.
fn comparison_pixels(before: Probe, after: Probe) -> u64 {
    let crop = pixels(after).min(u64::from(LOOK.0) * u64::from(LOOK.1));
    pixels(before).max(pixels(after)) + crop
}

#[test]
fn comparisons_fit_two_maximum_inputs_and_reserve_for_either_file() {
    let large = Probe {
        format: Format::Png,
        width: 5_000,
        height: 4_000,
    };
    let small = Probe {
        width: 1,
        height: 1,
        ..large
    };
    assert_eq!(comparison_pixels(large, small), 20_000_001);
    assert_eq!(comparison_pixels(small, large), 20_048_000);
    assert_eq!(comparison_pixels(large, large), 20_048_000);
    assert!(comparison_pixels(large, large) <= MAX_PIXELS_AT_ONCE);
}

pub struct Shared {
    state: Mutex<State>,
    desktop: Arc<dyn Desktop>,
    /// There may be work, room for more pixels, or one file less being written.
    changed: Condvar,
    /// There is something to draw.
    paint: Condvar,
}

/// A smaller picture.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub bytes: Vec<u8>,
    pub format: Format,
    pub width: u32,
    pub height: u32,
}

/// Why a picture has no result, in the person's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail {
    pub why: Spoken,
    /// Trying again may help.
    pub retry: bool,
}

impl Shared {
    pub fn new(state: State, desktop: Arc<dyn Desktop>) -> Shared {
        Shared {
            state: Mutex::new(state),
            desktop,
            changed: Condvar::new(),
            paint: Condvar::new(),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state from a thread: what follows from it is done and drawn soon.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let out = change(&mut state);
        state.pump();
        state.dirty = true;
        drop(state);
        self.paint.notify_one();
        self.changed.notify_all();
        out
    }

    pub fn wake(&self) {
        self.changed.notify_all();
    }

    /// Starts the threads, which go on until the process ends.
    pub fn start(self: &Arc<Shared>) {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        // One core is left for the person.
        for _ in 0..cores.saturating_sub(1).clamp(1, MAX_THREADS) {
            let shared = self.clone();
            std::thread::spawn(move || loop {
                let mut state = shared.lock();
                let task = loop {
                    match state.next() {
                        Some(task) => break task,
                        None => {
                            state = shared
                                .changed
                                .wait(state)
                                .unwrap_or_else(PoisonError::into_inner)
                        }
                    }
                };
                state.dirty = true;
                drop(state);
                shared.paint.notify_one();
                shared.run(task);
            });
        }
        let shared = self.clone();
        std::thread::spawn(move || loop {
            let state = shared.lock();
            let mut state = shared
                .paint
                .wait_while(state, |s| !s.dirty)
                .unwrap_or_else(PoisonError::into_inner);
            state.draw();
            drop(state);
            std::thread::sleep(FRAME);
        });
    }

    /// Waits until no file is being written, but no longer than `most`.
    pub fn settle(&self, most: Duration) {
        let state = self.lock();
        let _ = self
            .changed
            .wait_timeout_while(state, most, |s| s.writing > 0);
    }

    pub fn run(&self, task: Task) {
        let of = match &task {
            Task::Look { look, .. } => Err(*look),
            Task::Check { file, .. } | Task::Make { file, .. } => Ok(*file),
        };
        // A decoder that gives up on a strange file takes one picture with it, not the panel.
        let done = catch_unwind(AssertUnwindSafe(|| match task {
            Task::Look {
                look,
                before,
                after,
            } => self.look(look, &before, &after),
            Task::Check {
                file,
                body,
                original,
                size,
            } => {
                let made =
                    crate::tinify::check(body, original, size, || self.room(pixels(original)));
                self.finish(file, made);
            }
            Task::Make { file, job } => self.make(file, &job),
        }));
        if done.is_err() {
            self.change(|s| match of {
                Ok(file) => s.fail(
                    file,
                    Fail::again(Text::new(
                        "处理这张图片时出错",
                        "Something went wrong with this image.",
                    )),
                ),
                // This one, and not another the person went on to.
                Err(look) => s.looked(look, None),
            });
        }
    }

    /// Where the original of a picture is. One handed in again may be another picture under the old name: that is an
    /// original of its own then, and what was written for the one before is no longer this plug-in's to replace.
    fn original(&self, file: u32) -> Option<PathBuf> {
        let mut state = self.lock();
        let entry = state.entry(file)?;
        let original = entry.original.clone();
        if !std::mem::take(&mut entry.handed_in_again) {
            return Some(original);
        }
        let there = if entry.replaced() {
            entry.written.clone()
        } else {
            entry.read.clone()
        };
        drop(state);
        if there.is_none_or(|known| known.untouched()) {
            return Some(original);
        }
        let mut state = self.lock();
        let entry = state.entry(file)?;
        entry.written = None;
        entry.original.clone_from(&entry.path);
        Some(entry.original.clone())
    }

    fn make(&self, file: u32, job: &Job) {
        let Some(path) = self.original(file) else {
            return;
        };
        let read = read(&path).and_then(|(known, bytes)| {
            // The header first: what cannot be done is known before an upload spends a compression.
            let probe = tinyimg_core::probe(&bytes).map_err(explain)?;
            Ok((known, bytes, probe))
        });
        let (known, bytes, probe) = match read {
            Ok(read) => read,
            Err(fail) => return self.finish(file, Err(fail)),
        };
        if !self.change(|s| s.seen(file, known, bytes.len() as u64, probe)) {
            return;
        }
        let options = match job {
            Job::Cloud(key) => return self.change(|s| s.upload(file, key, &bytes)),
            Job::Local(options) => options,
        };
        let Some(room) = self.room_while(pixels(probe), |s| {
            s.entry(file).is_some_and(|e| e.phase == Phase::Working)
        }) else {
            return;
        };
        let made = match tinyimg_core::compress(&bytes, options) {
            Ok(Outcome::Shrunk {
                format,
                bytes,
                width,
                height,
                ..
            }) => Ok(Some(Made {
                bytes,
                format,
                width,
                height,
            })),
            Ok(Outcome::AlreadySmall { .. }) => Ok(None),
            Err(e) => Err(explain(e)),
        };
        drop(room);
        self.finish(file, made);
    }

    /// Writes what was made. A picture taken out of the list until now leaves nothing behind; from here on it stays there
    /// until the files are as the list says.
    fn finish(&self, file: u32, made: Result<Option<Made>, Fail>) {
        let mut state = self.lock();
        let Some(entry) = state.entry(file) else {
            return;
        };
        let made = match made {
            // The result in the original's place stays: without it nothing would be there.
            Ok(None) if entry.replaced() => {
                drop(state);
                let why = Text::new(
                    "这样压不小，保留了之前的结果",
                    "This didn’t make it any smaller, so the earlier result was kept.",
                );
                return self.change(|s| s.fail(file, Fail::for_good(why)));
            }
            Ok(made) => made,
            // What was written before stays: the original may be gone.
            Err(fail) => {
                let bin = entry.replaced().then(|| entry.original.clone());
                drop(state);
                let gone = Text::new(
                    "原图已经不在回收站里，保留了之前的结果",
                    "The original is no longer in the Recycle Bin, so the earlier result was kept.",
                );
                let fail = match bin {
                    Some(bin) if files::gone(&bin) => Fail::for_good(gone),
                    _ => fail,
                };
                return self.change(|s| s.fail(file, fail));
            }
        };
        let place = Place::of(entry);
        entry.phase = Phase::Writing;
        state.writing += 1;
        state.dirty = true;
        drop(state);
        self.paint.notify_one();
        let Some(made) = made else {
            let gone = catch_unwind(AssertUnwindSafe(|| place.leave_nothing()));
            return self.change(|s| {
                s.writing -= 1;
                let Some(entry) = s.entry(file) else { return };
                match gone.unwrap_or_else(|_| Err(ErrorKind::Other.into())) {
                    Ok(note) => {
                        (entry.written, entry.phase, entry.note) = (None, Phase::Small, note)
                    }
                    Err(e) => entry.changed(reason(&e)),
                }
            });
        };
        // Whatever happens, the file is no longer being written.
        let written = catch_unwind(AssertUnwindSafe(|| self.put(&place, &made)));
        self.change(|s| {
            s.writing -= 1;
            let Some(entry) = s.entry(file) else { return };
            let written = written.unwrap_or_else(|_| Err(ErrorKind::Other.into()));
            if matches!(&written, Err(e) if e.kind() == ErrorKind::ResourceBusy) {
                return entry.changed(Text::new(
                    "原图刚被改过，没有替换",
                    "The original was just changed, so it wasn’t replaced.",
                ));
            }
            entry.phase = match written {
                Ok(put) => {
                    entry.written = Some(put.written);
                    entry.note = put.note;
                    if let Some(bin) = put.bin {
                        entry.original = bin;
                    }
                    Phase::Done {
                        size: made.bytes.len() as u64,
                        width: made.width,
                        height: made.height,
                    }
                }
                // In the person's words: where a file is that could not go back.
                Err(e) if e.get_ref().is_some() => Phase::Failed(Fail::again(reason(&e))),
                Err(e) => Phase::Failed(Fail::again(match e.kind() {
                    ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Text::new(
                        "原图所在的文件夹不能写入",
                        "You can’t save files in the original’s folder.",
                    ),
                    ErrorKind::AlreadyExists => Text::new(
                        "原处刚有了别的文件，没有写入",
                        "Another file just appeared there, so nothing was saved.",
                    ),
                    ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
                        Text::new("磁盘空间不够", "There isn’t enough disk space.")
                    }
                    _ => Text::new("写入失败", "The file couldn’t be saved."),
                })),
            };
        });
    }

    /// Puts a result beside its original, or in its place.
    fn put(&self, place: &Place, made: &Made) -> std::io::Result<Put> {
        let mut note = None;
        if let Some(original) = place.original.as_ref().filter(|_| place.replace) {
            let recycle = |file: &Path| self.desktop.recycle(file);
            match files::replace_original(original, &made.bytes, recycle)? {
                Placed::Replaced(written, bin) => {
                    // The one written beside it before is not needed any more.
                    if let Some(before) = &place.before {
                        note = before.remove().unwrap_or_else(|e| Some(reason(&e)));
                    }
                    let bin = Some(bin);
                    return Ok(Put { written, bin, note });
                }
                Placed::Kept(why) => note = Some(why.into()),
            }
        }
        let before = place.before.as_ref();
        let (written, cleanup) = files::write(&place.path, made.format, before, &made.bytes)?;
        let note = match (note, cleanup) {
            (Some(reason), Some(warning)) => Some(Spoken::of(|| format!("{reason} · {warning}"))),
            (one, other) => one.or(other),
        };
        let bin = None;
        Ok(Put { written, bin, note })
    }

    fn look(&self, look: Look, before: &Path, after: &Path) {
        let both = read(before).and_then(|b| Ok((b.1, read(after)?.1)));
        let png = both.ok().and_then(|(before, after)| {
            let original = tinyimg_core::probe(&before).ok()?;
            let result = tinyimg_core::probe(&after).ok()?;
            let _room = self.room(comparison_pixels(original, result));
            tinyimg_core::compare(&before, &after, LOOK.0, LOOK.1).ok()
        });
        self.change(|s| s.looked(look, png));
    }

    /// Waits until there is room for the picture's pixels, which it takes until the answer is dropped.
    fn room(&self, pixels: u64) -> Room<'_> {
        self.room_while(pixels, |_| true)
            .expect("an unconditional wait cannot be cancelled")
    }

    /// Check under the same lock as the reservation, even when removal and room arrive together.
    fn room_while(&self, pixels: u64, wanted: impl Fn(&mut State) -> bool) -> Option<Room<'_>> {
        let mut state = self.lock();
        while wanted(&mut state) {
            if state.pixels == 0 || state.pixels + pixels <= MAX_PIXELS_AT_ONCE {
                state.pixels += pixels;
                return Some(Room {
                    shared: self,
                    pixels,
                });
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        None
    }
}

/// Where a result goes.
struct Place {
    path: PathBuf,
    /// The original as it was when it was read.
    original: Option<Known>,
    replace: bool,
    before: Option<Known>,
}

impl Place {
    fn of(entry: &Entry) -> Place {
        Place {
            path: entry.path.clone(),
            original: entry.read.clone(),
            replace: entry.replace && !entry.replaced(),
            before: entry.written.clone(),
        }
    }

    /// The one written under other settings goes: it is not what these give. Not when it is all that is left.
    fn leave_nothing(&self) -> std::io::Result<Option<Spoken>> {
        let Some(before) = &self.before else {
            return Ok(None);
        };
        if !self.original.as_ref().is_some_and(Known::untouched) {
            let why = Text::new(
                "原图刚被改过或不见了，保留了之前的结果",
                "The original was just changed or is missing, so the earlier result was kept.",
            );
            return Err(std::io::Error::other(Spoken::from(why)));
        }
        before.remove()
    }
}

/// Why, in the person's words where they are given ([`files`]), and else in Windows'.
fn reason(e: &std::io::Error) -> Spoken {
    let given = e.get_ref().and_then(|e| e.downcast_ref::<Spoken>());
    let given = given.cloned();
    given.unwrap_or_else(|| Spoken::of(|| files::said(e)))
}

/// Where a result is.
struct Put {
    written: Known,
    /// The original, when the result took its place.
    bin: Option<PathBuf>,
    note: Option<Spoken>,
}

struct Room<'a> {
    shared: &'a Shared,
    pixels: u64,
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.shared.lock().pixels -= self.pixels;
        self.shared.changed.notify_all();
    }
}

#[test]
fn a_picture_taken_out_of_the_list_stops_waiting_for_pixels() {
    let dir = crate::tests::Folder::new();
    let path = dir.file("a.png", include_bytes!("../../../testdata/icon.png"));
    let cancel: [fn(&mut State); 3] = [
        State::clear,
        |s| s.remove(s.files[0].id),
        |s| s.opened(None, &[]),
    ];
    for cancel in cancel {
        let shared = crate::TinyImg::default().shared;
        shared.lock().opened(None, &[]);
        let order = shared.lock().order();
        crate::take_in(&shared, vec![path.clone()], order);
        let full = shared.room(MAX_PIXELS_AT_ONCE);
        let task = shared.lock().next().unwrap();
        let worker = shared.clone();
        let (done, finished) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            worker.run(task);
            done.send(()).unwrap();
        });

        // Past seen(), but still unable to reserve even one pixel.
        let timeout = Duration::from_secs(5);
        let (mut state, _) = shared
            .changed
            .wait_timeout_while(shared.lock(), timeout, |s| s.files[0].probe.is_none())
            .unwrap();
        assert!(state.files[0].probe.is_some());
        cancel(&mut state);
        drop(state);
        shared.wake();
        finished.recv_timeout(timeout).unwrap();
        thread.join().unwrap();
        assert_eq!(shared.lock().pixels, MAX_PIXELS_AT_ONCE);
        drop(full);
        assert_eq!(shared.lock().pixels, 0);
        assert_eq!(dir.names(), ["a.png"]);
    }
}

fn read(path: &Path) -> Result<(Known, Vec<u8>), Fail> {
    let read = Known::read(path, MAX_FILE_BYTES).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Fail::again(Text::new("文件不见了", "The file is missing.")),
        ErrorKind::FileTooLarge => {
            let size = std::fs::metadata(path).map_or(0, |m| m.len());
            Fail::too_large(size.max(MAX_FILE_BYTES + 1))
        }
        _ => Fail::again(Text::new(
            "读不了这个文件，可能正被其他程序占用",
            "The file couldn’t be opened. Another app may be using it.",
        )),
    })?;
    if read.1.is_empty() {
        return Err(Fail::for_good(Text::new("空文件", "The file is empty.")));
    }
    Ok(read)
}

fn explain(e: Error) -> Fail {
    let why: Spoken = match e {
        Error::Unrecognised => Text::new(
            "内容不是 PNG、JPG 或 WebP",
            "This isn’t a PNG, JPG, or WebP image."
        ).into(),
        Error::Unsupported(Unsupported::Animated) => Text::new(
            "暂不支持动图",
            "Animated images aren’t supported yet."
        ).into(),
        Error::Unsupported(Unsupported::SixteenBitLossless) => {
            Text::new(
                "16 位 PNG 不能无损压缩，可改用「均衡」",
                "A 16-bit PNG can’t be compressed losslessly. Try Balanced instead."
            ).into()
        }
        Error::Unsupported(Unsupported::ColourMetadata) => {
            Text::new(
                "色彩描述档不是 RGB 或灰阶（如 CMYK），压缩会变色",
                "The color profile isn’t RGB or grayscale (it may be CMYK), so compressing would change the colors."
            ).into()
        }
        Error::TooLarge { width, height } => Spoken::of(|| trf!(
            zh: ("图片太大（{width}×{height}，上限 {} 万像素、单边 {}）", tinyimg_core::MAX_PIXELS / 10_000, tinyimg_core::MAX_SIDE),
            en: ("The image is too large ({width}×{height}; the limit is {} megapixels and {} px on a side).", tinyimg_core::MAX_PIXELS / 1_000_000, tinyimg_core::MAX_SIDE)
        )),
        Error::Decode(_) => Text::new("文件已损坏或不完整", "The file is damaged or incomplete.").into(),
        Error::Encode(_) => Text::new("编码失败", "The image couldn’t be compressed.").into(),
    };
    Fail { why, retry: false }
}

/// How much smaller `after` is than `before`.
pub fn saved(before: u64, after: u64) -> String {
    match 100 - (after * 100).div_ceil(before.max(1)).min(100) {
        0 => tr!("不到 1%", "<1%").into(),
        n => format!("{n}%"),
    }
}

/// `1.8 MB → 420 KB`.
pub fn change_text(before: u64, after: u64) -> String {
    format!("{} → {}", size_text(before), size_text(after))
}
