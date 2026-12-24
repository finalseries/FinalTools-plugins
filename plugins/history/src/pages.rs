//! The histories put together, and the search in them. A page is there once, whichever browsers it was visited in: a browser
//! that took over another's history has all of that again.

use std::cmp::Reverse;
use std::collections::HashMap;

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
    pub title: String,
    /// The last visit in each source that has it: which one, and when.
    visits: Vec<(usize, i64)>,
    /// What is searched: the title, a line break and the address, in lower case.
    text: String,
    /// Where in `text` the part of the address begins that is for the server, after `?` or `#`.
    tail: usize,
}

/// A page that was found, with the source where it was visited last, of those that were looked in.
#[derive(Clone, Copy)]
pub struct Hit<'a> {
    pub page: &'a Page,
    pub source: usize,
    pub time: i64,
}

impl Pages {
    pub fn new(read: Vec<(Source, Option<Vec<Visit>>)>) -> Pages {
        let mut all = Pages::default();
        let mut places: HashMap<String, usize> = HashMap::new();
        // When the title each page has was seen.
        let mut titled: Vec<i64> = Vec::new();
        for (source, (about, visits)) in read.into_iter().enumerate() {
            all.sources.push(about);
            let Some(visits) = visits else {
                all.failed.push(source);
                continue;
            };
            for Visit { url, title, time } in visits {
                let at = *places.entry(url).or_insert_with_key(|url| {
                    titled.push(i64::MIN);
                    all.pages.push(Page {
                        url: url.clone(),
                        title: String::new(),
                        visits: Vec::new(),
                        text: String::new(),
                        tail: 0,
                    });
                    all.pages.len() - 1
                });
                let page = &mut all.pages[at];
                match page.visits.last_mut() {
                    // Firefox may have an address twice.
                    Some((of, last)) if *of == source => *last = time.max(*last),
                    _ => page.visits.push((source, time)),
                }
                if time > titled[at] && !title.trim().is_empty() {
                    page.title = title;
                    titled[at] = time;
                }
            }
        }
        for page in &mut all.pages {
            let (address, tail) = parts(&page.url);
            page.text = format!("{}\n{}", page.title, decoded(address)).to_lowercase();
            page.tail = page.text.len();
            page.text += &decoded(tail).to_lowercase();
        }
        all
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// The pages with every word of `text`, visited since `since` in a source that `counts`, the last visited first. After
    /// them those where a word is only in the part of the address for the server: often that is a long key with every short
    /// word in it somewhere.
    pub fn find(&self, text: &str, since: i64, counts: impl Fn(&Source) -> bool) -> Vec<Hit<'_>> {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|w| decoded(bare(w)).to_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        let counts: Vec<bool> = self.sources.iter().map(counts).collect();
        let mut found: Vec<(bool, Hit)> = Vec::new();
        for page in &self.pages {
            let visits = page.visits.iter().filter(|(source, _)| counts[*source]);
            // Of two at the same moment the first source.
            let Some((source, time)) = visits.min_by_key(|(s, time)| (Reverse(*time), *s)) else {
                continue;
            };
            if *time >= since && words.iter().all(|w| page.text.contains(w)) {
                let front = &page.text[..page.tail];
                let far = !words.iter().all(|w| front.contains(w));
                let (source, time) = (*source, *time);
                found.push((far, Hit { page, source, time }));
            }
        }
        found.sort_by_key(|(far, hit)| (*far, Reverse(hit.time)));
        found.into_iter().map(|(_, hit)| hit).collect()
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
        let about = |h: &Hit| (h.page.title.clone(), h.source, h.time);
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
