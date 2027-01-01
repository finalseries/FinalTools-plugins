//! What the tests share: a folder, and a PDF as it is read by the process that ships.
#![allow(dead_code)]

pub mod make;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use preview_pdf::part::{About, Draw, Drawn, Lost, Page, Said};
use safe_read::{Ask, Book, Config, Failed, Previewer, Selected, State, View, Why};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::*;

pub const WORKER: &str = env!("CARGO_BIN_EXE_preview-pdf-test-worker");
pub const SOON: Duration = Duration::from_secs(20);

/// Removed with what is in it.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("preview-pdf-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Folder(folder)
    }

    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub struct Shown {
    pub previewer: Previewer,
    views: Receiver<View>,
    pub view: View,
}

/// What there is of a file as soon as there is anything.
pub fn show(path: &Path) -> Shown {
    let mut config = Config::new(WORKER);
    config.ahead = false;
    let (say, views) = channel();
    let previewer = Previewer::start(config, move |view| {
        let _ = say.send(view);
    })
    .unwrap();
    previewer.select(Selected::File(path.into()));
    loop {
        let view: View = views.recv_timeout(Duration::from_secs(30)).unwrap();
        match &view.state {
            State::Loading | State::Fetching => continue,
            State::Content(content) if content.coming => continue,
            _ => {}
        }
        return Shown {
            previewer,
            views,
            view,
        };
    }
}

impl Shown {
    pub fn why(&self) -> Option<Why> {
        match &self.view.state {
            State::Card(card) => card.why.clone(),
            _ => None,
        }
    }

    /// The next view that is as `is` says.
    pub fn until(&self, is: impl Fn(&View) -> bool) -> View {
        loop {
            let view = self.views.recv_timeout(SOON).unwrap();
            if is(&view) {
                return view;
            }
        }
    }
}

/// A picture of a page.
pub struct Sheet {
    pub size: (u32, u32),
    pub dots: Vec<u8>,
    pub drawn: Drawn,
}

impl Sheet {
    /// Blue, green and red there, of a picture that has 600 by 800 units.
    pub fn dot(&self, x: u32, y: u32) -> [u8; 3] {
        self.at(x * self.size.0 / 600, y * self.size.1 / 800)
    }

    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let at = (y * self.size.0 + x) as usize * 4;
        self.dots[at..at + 3].try_into().unwrap()
    }

    /// Which page of `make::mark` it is.
    pub fn number(&self) -> u32 {
        let dark = |bit: u32| self.dot(50 + bit * 30, 770)[0] < 128;
        (0..16).filter(|bit| dark(*bit)).map(|bit| 1 << bit).sum()
    }

    pub fn dark(&self) -> usize {
        self.dots
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|d| d[0] < 128)
            .count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Not {
    Lost(Lost),
    Failed(Failed),
}

/// A PDF that is being looked at.
pub struct Pdf {
    pub shown: Shown,
    pub book: Book,
    news: Receiver<()>,
    pub pages: RefCell<Vec<Page>>,
    pub about: RefCell<About>,
}

pub fn open(path: &Path) -> Pdf {
    let shown = show(path);
    let State::Content(content) = &shown.view.state else {
        panic!("{}: {:?}", path.display(), shown.view.state);
    };
    let book = content.book.clone().unwrap();
    let first = Said::from_bytes(content.parts.last().unwrap()).unwrap();
    let (tell, news) = channel();
    book.listen(move || {
        let _ = tell.send(());
    });
    let pdf = Pdf {
        shown,
        book,
        news,
        pages: RefCell::default(),
        about: RefCell::default(),
    };
    pdf.hear(&first);
    pdf
}

impl Pdf {
    pub fn hear(&self, said: &Said) {
        if let Said::Pages {
            first,
            pages,
            about,
        } = said
        {
            let mut all = self.pages.borrow_mut();
            assert!(*first as usize <= all.len(), "none is left out");
            for (n, page) in (*first as usize..).zip(pages) {
                match all.get(n) {
                    Some(known) => assert_eq!(known, page, "it is still the same"),
                    None => all.push(*page),
                }
            }
            *self.about.borrow_mut() = *about;
        }
    }

    /// The answer to that, or None once nothing more comes. All that is said besides is heard.
    #[track_caller]
    pub fn ask(&self, ask: Ask, limit: Duration) -> Option<Result<(Vec<u8>, Said), Failed>> {
        self.book.want(vec![ask.clone()]);
        let by = Instant::now() + limit;
        loop {
            while let Some(answer) = self.book.next() {
                let is_it = answer.ask.as_ref() == Some(&ask);
                if let Some(failed) = answer.failed {
                    assert!(is_it);
                    return Some(Err(failed));
                }
                let (last, dots) = answer.parts.split_last().unwrap();
                let said = Said::from_bytes(last).unwrap();
                self.hear(&said);
                if is_it {
                    return Some(Ok((dots.concat(), said)));
                }
            }
            if self.book.is_over().is_some() {
                return None;
            }
            let left = by.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "not in {limit:?}: {:?}", self.book);
            let _ = self.news.recv_timeout(left);
        }
    }

    #[track_caller]
    pub fn draw(&self, draw: Draw) -> Result<Sheet, Not> {
        match self
            .ask(draw.ask(), SOON)
            .unwrap_or_else(|| panic!("{:?}", self.book))
        {
            Err(failed) => Err(Not::Failed(failed)),
            Ok((_, Said::Lost(lost))) => Err(Not::Lost(lost)),
            Ok((dots, Said::Drawn(drawn))) => {
                let size = draw.area;
                assert_eq!(dots.len(), size.0 as usize * size.1 as usize * 4);
                Ok(Sheet { size, dots, drawn })
            }
            Ok((_, said)) => panic!("{said:?}"),
        }
    }

    /// The page with this number, from 1 on, 300 dots wide.
    #[track_caller]
    pub fn page(&self, number: u32) -> Result<Sheet, Not> {
        self.draw(Draw::all(number - 1, (300, 400)))
    }

    /// Until all pages are told.
    #[track_caller]
    pub fn all(&self) -> Vec<Page> {
        let by = Instant::now() + SOON;
        while !self.about.borrow().is_whole {
            while let Some(answer) = self.book.next() {
                self.hear(&Said::from_bytes(answer.parts.last().unwrap()).unwrap());
            }
            assert!(Instant::now() < by, "{:?}", self.book);
            let _ = self.news.recv_timeout(Duration::from_millis(100));
        }
        self.pages.borrow().clone()
    }

    pub fn about(&self) -> About {
        *self.about.borrow()
    }
}

/// How often that is in what a process can write to. What is looked for is said in another way, not to be found itself.
pub fn has(process: HANDLE, hidden: &[u8]) -> usize {
    let (mut at, mut count) = (0_usize, 0);
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let size = size_of_val(&info);
    // SAFETY: what is read is copied to where there is room for it, and what cannot be read is left out.
    while unsafe { VirtualQueryEx(process, Some(at as *const _), &mut info, size) } == size {
        let is_there = info.State == MEM_COMMIT && info.Type == MEM_PRIVATE;
        if is_there && info.Protect == PAGE_READWRITE {
            let mut bytes = vec![0; info.RegionSize];
            let mut got = 0;
            let to = bytes.as_mut_ptr().cast();
            let from = info.BaseAddress;
            // SAFETY: as above.
            let _ = unsafe { ReadProcessMemory(process, from, to, bytes.len(), Some(&mut got)) };
            let is_it = |w: &&[u8]| w.iter().zip(hidden).all(|(a, b)| a ^ 0x55 == *b);
            count += bytes[..got].windows(hidden.len()).filter(is_it).count();
        }
        at = info.BaseAddress as usize + info.RegionSize;
    }
    count
}
