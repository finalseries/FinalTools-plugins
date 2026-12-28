//! Files that are read as they are looked at, by the process that stays for it.
#![cfg(windows)]

mod common;

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use common::{Folder, Preview, SOON};
use safe_read::{Answer, Ask, Book, Failed, State};

struct Reading {
    preview: Preview,
    book: Book,
    news: Receiver<()>,
}

/// 64 KB of each number.
fn content(kind: &str) -> Vec<u8> {
    let mut all: Vec<u8> = (0..100).flat_map(|n| vec![n; 64 << 10]).collect();
    all[..kind.len()].copy_from_slice(kind.as_bytes());
    all
}

fn open(path: &Path) -> Reading {
    let preview = Preview::new();
    let view = preview.show(path);
    let State::Content(content) = view.state else {
        panic!("{:?}", common::brief(&view));
    };
    assert_eq!(content.parts.concat(), b"cover");
    let book = content.book.unwrap();
    let (tell, news) = channel();
    book.listen(move || {
        let _ = tell.send(());
    });
    let reading = Reading {
        preview,
        book,
        news,
    };
    let first = reading.next(SOON);
    assert_eq!((first.ask, first.parts.concat()), (None, b"more".to_vec()));
    reading
}

impl Reading {
    fn want(&self, all: &[&str]) {
        self.book
            .want(all.iter().map(|a| Ask::new(a.as_bytes())).collect());
    }

    #[track_caller]
    fn next(&self, limit: Duration) -> Answer {
        let by = Instant::now() + limit;
        loop {
            if let Some(answer) = self.book.next() {
                return answer;
            }
            let left = by.saturating_duration_since(Instant::now());
            if self.news.recv_timeout(left).is_err() {
                panic!("not in {limit:?}: {:?}", self.book);
            }
        }
    }

    /// The next one that is no news besides, as text or as what went wrong.
    #[track_caller]
    fn said(&self, limit: Duration) -> Result<String, (String, Failed)> {
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
        loop {
            let answer = self.next(limit);
            let Some(ask) = answer.ask else { continue };
            return match answer.failed {
                Some(failed) => Err((text(ask.bytes()), failed)),
                None => Ok(text(&answer.parts.concat())),
            };
        }
    }
}

#[test]
fn what_is_wanted_comes_in_that_order_and_what_is_not_any_more_does_not() {
    let folder = Folder::new("book");
    let reading = open(&folder.file("a.book", content("")));
    reading.want(&["page 7", "page 3"]);
    assert_eq!(reading.said(SOON).unwrap(), "page 7 [] 7");
    assert_eq!(reading.said(SOON).unwrap(), "page 3 [] 3");
    reading.want(&["slow 300", "page 1", "page 2"]);
    std::thread::sleep(Duration::from_millis(100));
    reading.want(&["page 2"]);
    // The first was begun already, and nobody hears of it.
    assert_eq!(reading.said(SOON).unwrap(), "page 2 [] 2");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(reading.book.next(), None);
}

#[test]
fn one_that_goes_wrong_is_that_ones_own_and_the_key_need_not_be_given_again() {
    let folder = Folder::new("book");
    std::thread::scope(|scope| {
        for (how, failed, limit) in [
            ("hang", Failed::Late, 10),
            ("exit", Failed::Broke, 3),
            ("grow", Failed::Memory, 8),
        ] {
            let path = folder.file(&format!("{how}.book"), content(""));
            scope.spawn(move || {
                let reading = open(&path);
                reading.want(&["key secret", how, "page 5"]);
                assert_eq!(reading.said(SOON).unwrap(), "key secret [secret] 0");
                let end = reading.said(Duration::from_secs(limit));
                assert_eq!(end, Err((how.to_owned(), failed)));
                assert_eq!(reading.said(SOON).unwrap(), "page 5 [secret] 5");
                assert_eq!(reading.book.is_over(), None);
            });
        }
    });
}

/// While it rests something is asked for and taken back at once. Nothing is late then.
#[test]
fn what_was_taken_back_at_once_is_not_waited_for_either() {
    let folder = Folder::new("book");
    let reading = open(&folder.file("a.book", content("")));
    for _ in 0..200 {
        reading.want(&["page 9"]);
        reading.want(&[]);
    }
    std::thread::sleep(Duration::from_millis(8_500));
    while let Some(answer) = reading.book.next() {
        assert_eq!(answer.failed, None);
    }
    assert_eq!(reading.book.is_over(), None);
    reading.want(&["page 3"]);
    assert_eq!(reading.said(SOON).unwrap(), "page 3 [] 3");
}

#[test]
fn what_nobody_wants_any_more_is_not_waited_for() {
    let folder = Folder::new("book");
    let reading = open(&folder.file("a.book", content("")));
    reading.want(&["hang"]);
    std::thread::sleep(Duration::from_millis(300));
    reading.want(&["page 9"]);
    assert_eq!(reading.said(Duration::from_secs(4)).unwrap(), "page 9 [] 9");
}

#[test]
fn one_that_cannot_go_on_ends_and_is_not_begun_again() {
    let folder = Folder::new("book");
    let preview = Preview::new();
    let view = preview.show(folder.file("lost.book", content("lost")));
    let State::Content(content_) = view.state else {
        panic!("{:?}", common::brief(&view));
    };
    let book = content_.book.unwrap();
    let by = Instant::now() + SOON;
    while book.is_over().is_none() {
        assert!(Instant::now() < by, "{book:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let reading = open(&folder.file("damaged.book", content("")));
    reading.want(&["damaged"]);
    let by = Instant::now() + SOON;
    while reading.book.is_over().is_none() {
        assert!(Instant::now() < by, "{:?}", reading.book);
        std::thread::sleep(Duration::from_millis(5));
    }
    // It can still be loaded anew.
    let view = reading.preview.reload();
    assert!(matches!(view.state, State::Content(c) if c.book.is_some()));
}

#[test]
fn one_that_shows_nothing_before_it_is_asked_ends_with_its_file_too() {
    let folder = Folder::new("book");
    let path = folder.file("bare.book", content("bare"));
    let preview = Preview::new();
    let view = preview.show(&path);
    let State::Content(shown) = view.state else {
        panic!("{:?}", common::brief(&view));
    };
    assert!(shown.parts.is_empty());
    let (tell, news) = channel();
    let book = shown.book.unwrap();
    book.listen(move || {
        let _ = tell.send(());
    });
    let reading = Reading {
        preview,
        book,
        news,
    };
    reading.want(&["page 4"]);
    assert_eq!(reading.said(SOON).unwrap(), "page 4 [] 4");
    std::fs::rename(&path, folder.path("other")).unwrap();
    folder.file("bare.book", content("bare, and another"));
    reading.want(&["page 5"]);
    let by = Instant::now() + SOON;
    while reading.book.is_over().is_none() {
        let next = reading.book.next();
        let is_empty = next.is_none_or(|a| a.ask.is_none() || a.parts.is_empty());
        assert!(is_empty && Instant::now() < by, "{:?}", reading.book);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(reading.book.is_over(), Some(None));
}

/// Somebody else has the file for themselves within two seconds, and nothing that was kept of it is given out afterwards.
#[test]
fn it_is_in_nobodys_way_and_ends_with_its_file() {
    let folder = Folder::new("book");
    std::thread::scope(|scope| {
        for how in ["written", "moved", "removed"] {
            let path = folder.file(&format!("{how}.book"), content(""));
            let to = folder.path(&format!("{how}.other"));
            scope.spawn(move || {
                let reading = open(&path);
                reading.want(&["page 4"]);
                assert_eq!(reading.said(SOON).unwrap(), "page 4 [] 4");
                let began = Instant::now();
                match how {
                    "written" => {
                        let file = std::fs::File::options().write(true).open(&path);
                        std::io::Write::write_all(&mut file.unwrap(), &[99; 1 << 20]).unwrap();
                    }
                    "moved" => std::fs::rename(&path, to).unwrap(),
                    _ => std::fs::remove_file(&path).unwrap(),
                }
                assert!(began.elapsed() < Duration::from_secs(2), "{how}");
                reading.want(&["page 4", "page 5"]);
                let view = reading.preview.until(SOON, |v| v.changed || v.gone);
                assert!(matches!(view.state, State::Content(_)));
                let by = Instant::now() + SOON;
                loop {
                    while let Some(answer) = reading.book.next() {
                        let is_empty = answer.ask.is_none() || answer.parts.is_empty();
                        assert!(is_empty, "{how}: {answer:?}");
                    }
                    if reading.book.is_over().is_some() {
                        break;
                    }
                    assert!(Instant::now() < by, "{how}: {:?}", reading.book);
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
    });
}
