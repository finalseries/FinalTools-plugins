//! The histories put together, and the search in them. A page is there once, whichever browsers it was visited in: a browser
//! that took over another's history has all of that again.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use crate::browsers::Source;
use crate::read::Visit;

#[derive(Default)]
pub struct Pages {
    pub sources: Vec<Source>,
    /// Those of the `sources` that could not be read.
    pub failed: Vec<usize>,
    pages: Vec<Page>,
}

pub struct Page {
    pub url: String,
    /// The last visit in each source that has it, in the order of the sources.
    visits: Vec<Last>,
    /// The address as it is searched: decoded, in lower case.
    address: String,
    /// Where in `address` the part begins that is for the server, after `?` or `#`.
    tail: usize,
}

struct Last {
    source: usize,
    time: i64,
    /// What the page was called there last, if anything, and when that was: a later visit may have had no title. One profile
    /// is not to show or find what another one saw.
    title: Option<(i64, Arc<Title>)>,
}

struct Title {
    shown: String,
    /// In lower case.
    searched: String,
}

/// A page that was found, as the sources that were looked in have it.
#[derive(Clone, Copy)]
pub struct Hit<'a> {
    pub page: &'a Page,
    /// The last title it had there, or nothing.
    pub title: &'a str,
    /// Where and when it was visited last, in millionths of a second since 1970.
    pub source: usize,
    pub time: i64,
}

impl Pages {
    pub fn new(read: Vec<(Source, Option<Vec<Visit>>)>) -> Pages {
        let mut all = Pages::default();
        let mut places: HashMap<String, usize> = HashMap::new();
        for (source, (about, visits)) in read.into_iter().enumerate() {
            all.sources.push(about);
            let Some(visits) = visits else {
                all.failed.push(source);
                continue;
            };
            for Visit { url, title, time } in visits {
                let at = *places.entry(url).or_insert_with_key(|url| {
                    let (address, tail) = searched(url);
                    all.pages.push(Page {
                        url: url.clone(),
                        visits: Vec::new(),
                        tail: address.len(),
                        address: address + &tail,
                    });
                    all.pages.len() - 1
                });
                all.pages[at].visited(source, title, time);
            }
        }
        all
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// The pages with every word of `text`, visited since `since` (as [`Hit::time`]) in a source that `counts`, the last visited first. After
    /// them those where a word is only in the part of the address for the server: often that is a long key with every short
    /// word in it somewhere.
    pub fn find(&self, text: &str, since: i64, counts: impl Fn(&Source) -> bool) -> Vec<Hit<'_>> {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|w| {
                let (address, tail) = searched(w);
                address + &tail
            })
            .filter(|w| !w.is_empty())
            .collect();
        let counts: Vec<bool> = self.sources.iter().map(counts).collect();
        let mut found: Vec<(bool, Hit)> = Vec::new();
        for page in &self.pages {
            let visits = || page.visits.iter().filter(|v| counts[v.source]);
            // Of two at the same moment the first source.
            let order = |v: &&Last| (Reverse(v.time), v.source);
            let Some(last) = visits().min_by_key(order).filter(|v| v.time >= since) else {
                continue;
            };
            let titles = visits().filter_map(|v| Some((v.source, v.title.as_ref()?)));
            let title = titles.min_by_key(|(source, (time, _))| (Reverse(*time), *source));
            let title = title.map(|(_, (_, title))| title);
            let named = |w: &String| title.is_some_and(|t| t.searched.contains(w));
            if words.iter().all(|w| named(w) || page.address.contains(w)) {
                let front = &page.address[..page.tail];
                let far = !words.iter().all(|w| named(w) || front.contains(w));
                let hit = Hit {
                    page,
                    title: title.map_or("", |t| &t.shown),
                    source: last.source,
                    time: last.time,
                };
                found.push((far, hit));
            }
        }
        found.sort_by_key(|(far, hit)| (*far, Reverse(hit.time)));
        found.into_iter().map(|(_, hit)| hit).collect()
    }
}

impl Page {
    fn visited(&mut self, source: usize, title: String, time: i64) {
        // Browsers that took over a history call the page the same: that is kept once.
        let titles = || self.visits.iter().filter_map(|v| v.title.as_ref());
        let same = titles().find(|(_, t)| t.shown == title);
        let title = (!title.trim().is_empty()).then(|| {
            let title = same.map(|(_, t)| t.clone()).unwrap_or_else(|| {
                let searched = title.to_lowercase();
                let shown = title;
                Arc::new(Title { shown, searched })
            });
            (time, title)
        });
        match self.visits.last_mut().filter(|v| v.source == source) {
            // Firefox may have an address twice.
            Some(last) => {
                last.time = time.max(last.time);
                let older = |(at, _): &(i64, _)| *at < time;
                if title.is_some() && last.title.as_ref().is_none_or(older) {
                    last.title = title;
                }
            }
            None => self.visits.push(Last {
                source,
                time,
                title,
            }),
        }
    }
}

/// An address as a person reads it: no `https://`, and words instead of `%E4%BD%A0`.
pub fn shown(url: &str) -> String {
    let (address, tail) = parts(url);
    let address = decoded(address) + &decoded(tail);
    let length = address.trim_end_matches('/').len();
    address[..length].to_string()
}

fn bare(url: &str) -> &str {
    let web = url.strip_prefix("https://").or(url.strip_prefix("http://"));
    web.or(url.strip_prefix("file:///")).unwrap_or(url)
}

/// What names the page, and what is after it from `?` or `#` on.
fn parts(url: &str) -> (&str, &str) {
    let url = bare(url);
    url.split_at(url.find(['?', '#']).unwrap_or(url.len()))
}

/// The [`parts`] as they are searched, each decoded by itself: one that is no text leaves the other readable. An address and
/// what is typed go through the same, so that a whole address finds its page.
fn searched(url: &str) -> (String, String) {
    let (address, tail) = parts(url);
    (
        decoded(address).to_lowercase(),
        decoded(tail).to_lowercase(),
    )
}

/// With each `%XX` as what it stands for; as it is when that is no text.
fn decoded(address: &str) -> String {
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digit = |i: usize| (*bytes.get(at + i)? as char).to_digit(16);
        match (bytes[at], digit(1), digit(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| address.to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::browsers::BROWSERS;

    pub fn source(browser: &str, profile: &str) -> Source {
        Source {
            browser: BROWSERS.iter().find(|b| b.name == browser).unwrap(),
            profile: profile.into(),
            file: format!(r"C:\{browser}\{profile}\History").into(),
            exe: Some(format!(r"C:\{browser}.exe").into()),
        }
    }

    pub fn visit(url: &str, title: &str, time: i64) -> Visit {
        Visit {
            url: url.into(),
            title: title.into(),
            time,
        }
    }

    fn found<'a>(pages: &'a Pages, text: &str) -> Vec<&'a str> {
        let hits = pages.find(text, 0, |_| true);
        hits.iter().map(|h| h.page.url.as_str()).collect()
    }

    #[test]
    fn a_page_of_several_browsers_is_there_once() {
        let pages = Pages::new(vec![
            (
                source("Chrome", "a"),
                Some(vec![
                    visit("https://a/", "old", 10),
                    visit("https://b/", "b", 20),
                ]),
            ),
            (source("Edge", "b"), None),
            (
                source("ego lite", "c"),
                Some(vec![
                    visit("https://a/", "new", 30),
                    visit("https://b/", " ", 20),
                ]),
            ),
        ]);
        assert_eq!((pages.count(), &pages.failed), (2, &vec![1]));
        let all = pages.find("", 0, |_| true);
        let about = |h: &Hit| (h.title.to_string(), h.source, h.time);
        assert_eq!(about(&all[0]), ("new".into(), 2, 30));
        assert_eq!(
            about(&all[1]),
            ("b".into(), 0, 20),
            "a title that is there, in the first of the two"
        );
        let chrome = pages.find("", 0, |s| s.browser.name == "Chrome");
        assert_eq!(chrome.iter().map(|h| h.time).collect::<Vec<_>>(), [20, 10]);
        assert_eq!(pages.find("", 25, |_| true).len(), 1);
        assert_eq!(pages.find("", 25, |s| s.browser.name == "Chrome").len(), 0);
    }

    #[test]
    fn a_profile_shows_and_finds_only_what_it_saw_itself() {
        let pages = Pages::new(vec![
            (
                source("Chrome", "work"),
                Some(vec![visit("https://a/", "Report", 10)]),
            ),
            (
                source("Chrome", "home"),
                Some(vec![visit("https://a/", "Secret", 20)]),
            ),
            (source("Edge", ""), Some(vec![visit("https://a/", "", 30)])),
        ]);
        let titles = |text: &str, profile: &str| -> Vec<String> {
            let hits = pages.find(text, 0, |s| s.profile == profile);
            hits.iter().map(|h| h.title.to_string()).collect()
        };
        assert_eq!(titles("", "work"), ["Report"]);
        assert_eq!(titles("report", "work"), ["Report"]);
        assert_eq!(titles("secret", "work"), [""; 0]);
        assert_eq!(titles("secret", "home"), ["Secret"]);
        assert_eq!(titles("", ""), [""]);
        let all = pages.find("", 0, |_| true);
        assert_eq!((all[0].title, all[0].source), ("Secret", 2));
    }

    #[test]
    fn an_address_twice_in_one_history_is_one_visit() {
        let twice = vec![
            visit("https://a/", "new", 20),
            visit("https://a/", "old", 10),
        ];
        let pages = Pages::new(vec![(source("Firefox", ""), Some(twice))]);
        let found = pages.find("", 0, |_| true);
        assert_eq!((found.len(), found[0].title, found[0].time), (1, "new", 20));
    }

    #[test]
    fn a_title_is_as_old_as_the_visit_that_had_it() {
        let old = || visit("https://a/", "old", 10);
        let untitled = || visit("https://a/", "", 30);
        for twice in [vec![old(), untitled()], vec![untitled(), old()]] {
            let pages = Pages::new(vec![
                (source("Firefox", ""), Some(twice)),
                (
                    source("Chrome", ""),
                    Some(vec![visit("https://a/", "new", 20)]),
                ),
            ]);
            let found = pages.find("", 0, |_| true);
            assert_eq!(
                (found[0].title, found[0].source, found[0].time),
                ("new", 0, 30)
            );
            assert!(pages.find("old", 0, |_| true).is_empty());
            let found = pages.find("old", 0, |s| s.browser.name == "Firefox");
            assert_eq!((found[0].title, found[0].time), ("old", 30));
        }
    }

    #[test]
    fn a_whole_address_finds_its_page_whatever_is_in_it() {
        for url in [
            "https://a.example/%E4%BD%A0?q=%FF",
            "https://a.example/%FF?q=%E4%BD%A0",
            "https://a.example/%E4%BD%A0#%E5%A5%BD",
        ] {
            let pages = Pages::new(vec![(
                source("Chrome", ""),
                Some(vec![visit(url, "", 1), visit("https://b.example/", "", 2)]),
            )]);
            assert_eq!(found(&pages, url), [url]);
        }
    }

    #[test]
    fn every_word_is_looked_for_in_the_title_and_the_address() {
        let wiki = "https://zh.wikipedia.org/wiki/%E6%B5%8F%E8%A7%88%E5%99%A8";
        let key = "https://key/?token=rUsTy";
        let pages = Pages::new(vec![(
            source("Chrome", "a"),
            Some(vec![
                visit(wiki, "维基百科", 1),
                visit("https://doc.rust-lang.org/std/", "std - Rust", 2),
                visit("http://broken/%FF%zz%", "", 3),
                visit(key, "Key", 4),
            ]),
        )]);
        assert_eq!(found(&pages, "浏览器 维基"), [wiki]);
        assert_eq!(found(&pages, &format!(" {wiki} ")), [wiki]);
        assert_eq!(
            found(&pages, "RUST"),
            ["https://doc.rust-lang.org/std/", key],
            "a key comes last"
        );
        assert_eq!(found(&pages, "rust std nothing"), [""; 0]);
        assert_eq!(found(&pages, "%ff"), ["http://broken/%FF%zz%"]);
        assert_eq!(found(&pages, "https://").len(), 4);
    }

    #[test]
    fn an_address_is_shown_as_a_person_reads_it() {
        assert_eq!(shown("https://a.b/"), "a.b");
        assert_eq!(shown("http://a.b/%E4%BD%A0?q=%E5%A5%BD#x"), "a.b/你?q=好#x");
        assert_eq!(shown("file:///C:/a%20b.pdf"), "C:/a b.pdf");
        assert_eq!(shown("https://a/%"), "a/%");
        assert_eq!(shown("https://a/%4"), "a/%4");
        assert_eq!(shown("https://a/%你"), "a/%你");
    }
}
