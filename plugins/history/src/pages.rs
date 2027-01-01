//! The histories put together, and the search in them. A page is there once, whichever browsers it was visited in: a browser
//! that took over another's history has all of that again.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

use crate::browsers::Source;
use crate::read::Visit;

#[derive(Default)]
pub struct Pages {
    pub sources: Vec<Source>,
    /// Those of the `sources` that could not be read.
    pub failed: Vec<usize>,
    pages: Vec<Page>,
    recent: OnceLock<Recent>,
}

/// Without words or filters the order never ages. Keep just the visible groups' latest
/// addresses and the count before truncation, for the lifetime of these histories.
struct Recent {
    latest: Vec<usize>,
    total: usize,
}

pub struct Page {
    pub url: String,
    /// The last visit in each source that has it, in the order of the sources.
    visits: Vec<Last>,
    /// The address as it is searched: decoded, in lower case.
    address: String,
    /// Where in `address` the part begins that is for the server, after `?` or `#`.
    tail: usize,
    /// The same for addresses that differ only in what does not change the page ([`essence`]).
    essence: u64,
}

struct Last {
    source: usize,
    time: i64,
    count: u32,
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
        // Number pages in order of first appearance. The map only borrows the addresses and can go away before
        // we move them into the pages. Histories can overlap, so size the map for the largest one to start with.
        let histories = read.iter().filter_map(|(_, visits)| visits.as_ref());
        let sizes = histories.clone().map(Vec::len);
        let mut places: HashMap<&str, usize> =
            HashMap::with_capacity(sizes.clone().max().unwrap_or(0));
        let mut order = Vec::with_capacity(sizes.sum());
        for visit in histories.flatten() {
            let next = places.len();
            order.push(*places.entry(&visit.url).or_insert(next));
        }
        let count = places.len();
        drop(places);

        let mut all = Pages {
            pages: Vec::with_capacity(count),
            ..Pages::default()
        };
        let mut order = order.into_iter();
        for (source, (about, visits)) in read.into_iter().enumerate() {
            all.sources.push(about);
            let Some(visits) = visits else {
                all.failed.push(source);
                continue;
            };
            for visit in visits {
                let Visit {
                    url,
                    title,
                    time,
                    count,
                } = visit;
                let at = order.next().expect("one page number per visit");
                if at == all.pages.len() {
                    let (address, tail) = searched(&url);
                    all.pages.push(Page {
                        essence: essence(&url),
                        url,
                        visits: Vec::with_capacity(1),
                        tail: address.len(),
                        address: address + &tail,
                    });
                }
                all.pages[at].visited(source, title, time, count);
            }
        }
        all
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// The pages with every word of `text`, visited since `since` (as [`Hit::time`], and so is `now`) in a source that `counts`.
    /// Without a word the last visited is first. With words the likeliest comes first. Last are those
    /// where a word is only in the part of the address for the server: often that is a long key with every short word in it
    /// somewhere. Several with the same title and in [`essence`] the same address are one, as it was visited last.
    pub fn find(
        &self,
        text: &str,
        since: i64,
        now: i64,
        counts: impl Fn(&Source) -> bool,
    ) -> Vec<Hit<'_>> {
        self.first(text, since, now, counts, usize::MAX, &mut None)
            .0
    }

    /// The first hits and the exact total. Only pass candidates from the same pages and sources
    /// with an equal or earlier cutoff.
    pub(crate) fn first(
        &self,
        text: &str,
        since: i64,
        now: i64,
        counts: impl Fn(&Source) -> bool,
        limit: usize,
        previous: &mut Option<Candidates>,
    ) -> (Vec<Hit<'_>>, usize) {
        let words: Vec<String> = text
            .split_whitespace()
            .map(|w| {
                let (address, tail) = searched(w);
                address + &tail
            })
            .filter(|w| !w.is_empty())
            .collect();
        let counts: Vec<bool> = self.sources.iter().map(counts).collect();
        let hit = |index: usize| {
            let page = &self.pages[index];
            let (last, title) = page.current(&counts, since).unwrap();
            Hit {
                page,
                title: title.map_or("", |t| &t.shown),
                source: last.source,
                time: last.time,
            }
        };
        // The panel asks for 200 rows. Bound the indices to 2 KiB on 64-bit, even for other callers.
        let remember = (1..=256).contains(&limit)
            && words.is_empty()
            && since == i64::MIN
            && counts.iter().all(|&yes| yes);
        if remember {
            if let Some(recent) = self.recent.get() {
                let n = limit.min(recent.total);
                if let Some(indices) = recent.latest.get(..n) {
                    *previous = None;
                    return (indices.iter().copied().map(hit).collect(), recent.total);
                }
            }
        }
        let keep = limit != usize::MAX && !words.is_empty() && text.len() <= 4096;
        let mut groups = self.rank(words, &counts, since, now, keep, previous);
        // The first matching address breaks ties just as in a stable sort of the groups.
        let order = |a: &Group, b: &Group| {
            a.far
                .cmp(&b.far)
                .then_with(|| b.best.total_cmp(&a.best))
                .then_with(|| b.time.cmp(&a.time))
                .then_with(|| a.first.cmp(&b.first))
        };
        let total = groups.len();
        if total > limit {
            groups.select_nth_unstable_by(limit, order);
            groups.truncate(limit);
        }
        groups.sort_unstable_by(order);
        if remember {
            self.recent.get_or_init(|| Recent {
                latest: groups.iter().map(|group| group.latest).collect(),
                total,
            });
        }
        let hits = groups.into_iter().map(|group| hit(group.latest)).collect();
        (hits, total)
    }

    fn rank(
        &self,
        words: Vec<String>,
        counts: &[bool],
        since: i64,
        now: i64,
        mut keep: bool,
        previous: &mut Option<Candidates>,
    ) -> Vec<Group> {
        let mut groups = Vec::new();
        // A later cutoff only excludes pages: titles and counts still use all selected visits.
        // If even a hidden alias expires, rebuild the groups below in surviving page order.
        if let Some(old) = previous.as_ref().filter(|old| {
            old.words == words
                && (since == i64::MIN || old.hits.iter().all(|hit| hit.time >= since))
        }) {
            // Each address ages separately, including those hidden behind another address or below the limit.
            for hit in &old.hits {
                hit.rank(now, &mut groups);
            }
            return groups;
        }

        // Test normalized words: another character can complete a percent escape or change the case folding.
        let first_word = previous
            .as_mut()
            .filter(|old| old.words.first() == words.first())
            .and_then(|old| {
                // Backspacing through later words can bring back pages hidden by them.
                // Keep only the original indices, at most 32 KiB on 64-bit.
                if old.words.len() == 1 && words.len() > 1 && old.hits.len() <= 4096 {
                    Some(old.hits.iter().map(|hit| hit.index).collect())
                } else {
                    old.first_word.take()
                }
            });
        let subset = previous.take().filter(|old| {
            old.words.len() <= words.len()
                && old
                    .words
                    .iter()
                    .zip(&words)
                    .all(|(old, new)| new.starts_with(old))
        });
        let mut places = HashMap::new();
        let unfiltered = words.is_empty() && since == i64::MIN && counts.iter().all(|&yes| yes);
        let mut check = |index: usize| {
            // Estimate from the first eighth of the initial list. Many pages can be untitled or aliases.
            if unfiltered && index == self.pages.len() / 8 {
                places.reserve(7 * places.len().min(MAX_HITS / 8));
            }
            let page = &self.pages[index];
            let (last, title) = page.current(counts, since)?;
            let named = |w: &String| title.is_some_and(|t| t.searched.contains(w));
            if !words.iter().all(|w| page.address.contains(w) || named(w)) {
                return None;
            }
            let front = &page.address[..page.tail];
            let far = !words.iter().all(|w| named(w) || front.contains(w));
            let count = page
                .visits
                .iter()
                .filter(|v| counts[v.source])
                .map(|v| v.count)
                .max()
                .unwrap_or(0);
            let weight = weight(&words, title.map_or("", |t| &t.searched), front, count);
            // Without a title nothing says two addresses are the same page.
            let group = match title {
                Some(t) => *places
                    .entry((page.essence, t.shown.as_str()))
                    .or_insert(groups.len()),
                None => groups.len(),
            };
            let hit = Candidate {
                index,
                group,
                time: last.time,
                far,
                weight,
            };
            hit.rank(now, &mut groups);
            Some(hit)
        };
        // At most 10 MiB of hits on 64-bit. If we run out, finish ranking but keep no partial list.
        const MAX_HITS: usize = 1 << 18;
        let mut hits = Vec::new();
        if let Some(old) = subset {
            hits = old
                .hits
                .into_iter()
                .filter_map(|hit| check(hit.index))
                .collect();
            hits.shrink_to_fit();
        } else if let Some(indices) = &first_word {
            hits = indices.iter().copied().filter_map(check).collect();
        } else {
            for hit in (0..self.pages.len()).filter_map(check) {
                if keep && hits.len() < MAX_HITS {
                    hits.push(hit);
                } else if keep {
                    keep = false;
                    hits = Vec::new();
                }
            }
        }
        if keep {
            *previous = Some(Candidates {
                words,
                hits,
                first_word,
            });
        }
        groups
    }
}

impl Page {
    #[inline]
    fn current(&self, counts: &[bool], since: i64) -> Option<(&Last, Option<&Title>)> {
        if let [last] = self.visits.as_slice() {
            return (counts[last.source] && last.time >= since)
                .then(|| (last, last.title.as_ref().map(|(_, t)| t.as_ref())));
        }
        let visits = || self.visits.iter().filter(|v| counts[v.source]);
        // Of two at the same moment the first source.
        let last = visits()
            .min_by_key(|v| (Reverse(v.time), v.source))
            .filter(|v| v.time >= since)?;
        let titles = visits().filter_map(|v| Some((v.source, v.title.as_ref()?)));
        let title = titles.min_by_key(|(source, (time, _))| (Reverse(*time), *source));
        Some((last, title.map(|(_, (_, title))| title.as_ref())))
    }
}

/// Every matching address before grouping, in page order.
pub(crate) struct Candidates {
    words: Vec<String>,
    hits: Vec<Candidate>,
    first_word: Option<Vec<usize>>,
}

struct Candidate {
    index: usize,
    group: usize,
    time: i64,
    far: bool,
    weight: f64,
}

struct Group {
    first: usize,
    latest: usize,
    time: i64,
    far: bool,
    best: f64,
}

impl Candidate {
    fn rank(&self, now: i64, groups: &mut Vec<Group>) {
        const DAY: f64 = 86_400e6;
        let days = (now - self.time).max(0) as f64 / DAY;
        let likely = self.weight / (1.0 + days / 2.0);
        if let Some(group) = groups.get_mut(self.group) {
            group.far &= self.far;
            group.best = group.best.max(likely);
            if self.time > group.time {
                group.latest = self.index;
                group.time = self.time;
            }
        } else {
            groups.push(Group {
                first: self.index,
                latest: self.index,
                time: self.time,
                far: self.far,
                best: likely,
            });
        }
    }
}

/// The part of the score that does not age. The tenth visit adds less than the second.
fn weight(words: &[String], title: &str, front: &str, count: u32) -> f64 {
    if words.is_empty() {
        return 0.0;
    }
    let host = &front[..front.find('/').unwrap_or(front.len())];
    let fits = |word: &String| {
        let site = |at: usize| at == 0 || host[..at].ends_with('.');
        let named = host.match_indices(word.as_str()).any(|(at, _)| site(at));
        if named || front.starts_with(word) || title.starts_with(word) {
            3.0
        } else if title.contains(word) {
            // Hardly less: a Chinese title has its words anywhere.
            2.5
        } else {
            1.0
        }
    };
    let fit = words.iter().map(fits).sum::<f64>() / words.len() as f64;
    fit * (1.0 + f64::from(count.max(1)).ln())
}

/// What is left of an address without what does not change the page: `https:` or `http:`, `www.`, the last `/`, where the
/// reader came from, and the place on the page. Some pages keep in that place which one of them it is, after `#/` or `#!`.
/// The rest is as it was written, since only in the name of the site capital letters are the same as small ones.
fn essence(url: &str) -> u64 {
    let url = bare(url);
    let (url, place) = url.split_at(url.find('#').unwrap_or(url.len()));
    let (page, query) = url.split_once('?').unwrap_or((url, ""));
    let (site, path) = page.split_at(page.find('/').unwrap_or(page.len()));
    let site = site.to_ascii_lowercase();
    let from = |name: &str| {
        const OTHERS: [&str; 6] = [
            "fbclid",
            "gclid",
            "msclkid",
            "spm",
            "spm_id_from",
            "vd_source",
        ];
        name.starts_with("utm_") || OTHERS.contains(&name)
    };
    let kept = query.split('&');
    let kept = kept.filter(|p| !p.is_empty() && !from(p.split('=').next().unwrap_or(p)));
    let routed = place.starts_with("#/") || place.starts_with("#!");
    let mut hasher = DefaultHasher::new();
    site.strip_prefix("www.").unwrap_or(&site).hash(&mut hasher);
    path.trim_end_matches('/').hash(&mut hasher);
    kept.for_each(|p| p.hash(&mut hasher));
    if routed { place } else { "" }.hash(&mut hasher);
    hasher.finish()
}

impl Page {
    fn visited(&mut self, source: usize, title: String, time: i64, count: u32) {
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
                last.count = count.max(last.count);
                let older = |(at, _): &(i64, _)| *at < time;
                if title.is_some() && last.title.as_ref().is_none_or(older) {
                    last.title = title;
                }
            }
            None => self.visits.push(Last {
                source,
                time,
                count,
                title,
            }),
        }
    }
}

/// An address as a person reads it: no `https://`, and words instead of `%E4%BD%A0`.
pub fn shown(url: &str) -> String {
    let (address, tail) = parts(url);
    let address = address.strip_prefix("www.").unwrap_or(address);
    let address = decoded(address) + &decoded(tail);
    address.trim_end_matches('/').to_owned()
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
    let lower = |part: &str| {
        if part.as_bytes().contains(&b'%') {
            decoded(part).to_lowercase()
        } else {
            part.to_lowercase()
        }
    };
    (lower(address), lower(tail))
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
        }
    }

    pub fn visit(url: &str, title: &str, time: i64) -> Visit {
        Visit {
            url: url.into(),
            title: title.into(),
            time,
            count: 1,
        }
    }

    fn found<'a>(pages: &'a Pages, text: &str) -> Vec<&'a str> {
        let hits = pages.find(text, 0, 0, |_| true);
        hits.iter().map(|h| h.page.url.as_str()).collect()
    }

    #[test]
    fn clearing_a_search_restores_recent_groups_and_their_exact_total() {
        let latest = "https://a/?utm_source=new";
        let pages = Pages::new(vec![
            (
                source("Chrome", "work"),
                Some(vec![
                    visit("https://a/", "Report", 10),
                    visit("https://b/", "Tied", 30),
                    visit(latest, "Report", 20),
                    visit("https://c/", "", 5),
                ]),
            ),
            (source("Edge", ""), None),
            (source("Chrome", "home"), Some(vec![visit(latest, "", 30)])),
        ]);
        let mut previous = None;
        let all = |_: &Source| true;
        let recent = |text, now, limit, previous: &mut Option<Candidates>| {
            pages.first(text, i64::MIN, now, all, limit, previous)
        };
        assert!(pages.recent.get().is_none());
        let (first, total) = recent("", 30, 2, &mut previous);
        assert_eq!((first.len(), total), (2, 3));
        assert_eq!(pages.recent.get().unwrap().latest.len(), 2);
        let (_, matches) = recent("tied", 31, 2, &mut previous);
        assert_eq!(matches, 1);
        assert!(previous.is_some());
        let (again, total) = recent("  ", 60, 2, &mut previous);
        assert!(previous.is_none());
        assert_eq!((again.len(), total), (2, 3));
        for hits in [first, again] {
            assert_eq!(hits[0].page.url, latest);
            assert_eq!(
                (hits[0].title, hits[0].source, hits[0].time),
                ("Report", 2, 30)
            );
            assert_eq!(hits[1].page.url, "https://b/");
        }
        let (short, total) = recent("", 60, 1, &mut previous);
        assert_eq!((short.len(), total), (1, 3));
        let (long, total) = recent("", 60, 3, &mut previous);
        assert_eq!((long.len(), total), (3, 3));
        assert_eq!(long[2].page.url, "https://c/");
    }

    #[test]
    fn recent_pages_are_local_to_one_unfiltered_history() {
        let work = source("Chrome", "work");
        let pages = Pages::new(vec![
            (work.clone(), Some(vec![visit("https://a/", "Work", 10)])),
            (
                source("Chrome", "home"),
                Some(vec![visit("https://b/", "Home", 20)]),
            ),
        ]);
        let all = |_: &Source| true;
        let filtered = || {
            let work = |s: &Source| s.profile == "work";
            let (hits, total) = pages.first("", i64::MIN, 30, work, 200, &mut None);
            assert_eq!((hits[0].title, total), ("Work", 1));
            let (hits, total) = pages.first("", 15, 30, all, 200, &mut None);
            assert_eq!((hits[0].title, total), ("Home", 1));
        };
        filtered();
        assert_eq!(pages.find("", i64::MIN, 30, all).len(), 2);
        assert!(pages.recent.get().is_none());
        assert_eq!(pages.first("", i64::MIN, 30, all, 200, &mut None).1, 2);
        filtered();
        let fresh = Pages::new(vec![(work, Some(vec![visit("https://c/", "New", 40)]))]);
        let (hits, total) = fresh.first("", i64::MIN, 50, all, 200, &mut None);
        assert_eq!((hits[0].title, total), ("New", 1));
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
        let all = pages.find("", 0, 0, |_| true);
        let about = |h: &Hit| (h.title.to_string(), h.source, h.time);
        assert_eq!(about(&all[0]), ("new".into(), 2, 30));
        assert_eq!(
            about(&all[1]),
            ("b".into(), 0, 20),
            "a title that is there, in the first of the two"
        );
        let chrome = pages.find("", 0, 0, |s| s.browser.name == "Chrome");
        assert_eq!(chrome.iter().map(|h| h.time).collect::<Vec<_>>(), [20, 10]);
        assert_eq!(pages.find("", 25, 0, |_| true).len(), 1);
        assert_eq!(
            pages.find("", 25, 0, |s| s.browser.name == "Chrome").len(),
            0
        );
    }

    #[test]
    fn pages_keep_their_first_position_across_revisits_and_missing_histories() {
        let first = "https://z/İΣ?key=%E4%BD%A0";
        let second = "https://b/";
        let third = "https://a/";
        let pages = Pages::new(vec![
            (
                source("Firefox", "work"),
                Some(vec![
                    visit(first, "Work", 10),
                    visit(second, "B", 30),
                    Visit {
                        count: 7,
                        ..visit(first, "", 30)
                    },
                ]),
            ),
            (source("Edge", ""), None),
            (source("Chrome", ""), Some(vec![])),
            (
                source("Firefox", "home"),
                Some(vec![visit(third, "A", 30), visit(first, "Home", 30)]),
            ),
        ]);
        assert_eq!(pages.failed, [1]);
        assert_eq!(found(&pages, ""), [first, second, third]);
        let page = &pages.pages[0];
        let visits = page.visits.iter().map(|v| (v.source, v.time, v.count));
        assert!(visits.eq([(0, 30, 7), (3, 30, 1)]));
        assert_eq!(page.address, "z/i\u{307}ς?key=你");
        assert_eq!(&page.address[page.tail..], "?key=你");
        let all = pages.find("", 0, 0, |_| true);
        assert_eq!((all[0].source, all[0].title), (0, "Home"));
        let work = pages.find("", 0, 0, |s| s.profile == "work");
        assert_eq!(work[0].title, "Work");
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
            let hits = pages.find(text, 0, 0, |s| s.profile == profile);
            hits.iter().map(|h| h.title.to_string()).collect()
        };
        assert_eq!(titles("", "work"), ["Report"]);
        assert_eq!(titles("report", "work"), ["Report"]);
        assert_eq!(titles("secret", "work"), [""; 0]);
        assert_eq!(titles("secret", "home"), ["Secret"]);
        assert_eq!(titles("", ""), [""]);
        let all = pages.find("", 0, 0, |_| true);
        assert_eq!((all[0].title, all[0].source), ("Secret", 2));
    }

    #[test]
    fn an_address_twice_in_one_history_is_one_visit() {
        let twice = vec![
            visit("https://a/", "new", 20),
            visit("https://a/", "old", 10),
        ];
        let pages = Pages::new(vec![(source("Firefox", ""), Some(twice))]);
        let found = pages.find("", 0, 0, |_| true);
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
            let found = pages.find("", 0, 0, |_| true);
            assert_eq!(
                (found[0].title, found[0].source, found[0].time),
                ("new", 0, 30)
            );
            assert!(pages.find("old", 0, 0, |_| true).is_empty());
            let found = pages.find("old", 0, 0, |s| s.browser.name == "Firefox");
            assert_eq!((found[0].title, found[0].time), ("old", 30));
        }
    }

    #[test]
    fn search_decodes_the_address_and_tail_independently() {
        let path = "https://A/ΟΣ?q=%FF";
        let tail = "https://B/%FF#ΟΣ";
        let pages = Pages::new(vec![(
            source("Chrome", ""),
            Some(vec![visit(path, "", 1), visit(tail, "", 2)]),
        )]);
        assert_eq!(found(&pages, "ος"), [path, tail]);
        assert_eq!(found(&pages, "a/%CE%9F%CE%A3?q=%ff"), [path]);
        assert_eq!(found(&pages, "b/%ff#%CE%9F%CE%A3"), [tail]);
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

    const DAY: i64 = 86_400_000_000;

    #[test]
    fn the_likeliest_page_comes_first() {
        let often = |url: &str, title: &str, time: i64, count: u32| Visit {
            count,
            ..visit(url, title, time)
        };
        let now = 100 * DAY;
        let pages = Pages::new(vec![(
            source("Chrome", ""),
            Some(vec![
                often("https://github.com/", "GitHub", now - DAY / 2, 200),
                often("https://github.com/a/b", "a/b", now - 1000, 1),
                often("https://blog/", "Moving off GitHub", now - 10, 1),
                often("https://x/github-tips", "Tips", now, 1),
                often("https://notgithub.com/", "", now - 5, 1),
                often("https://github.com/old", "Old", now - 90 * DAY, 9),
            ]),
        )]);
        let urls = |text: &str| -> Vec<&str> {
            let hits = pages.find(text, 0, now, |_| true);
            hits.iter().map(|h| h.page.url.as_str()).collect()
        };
        assert_eq!(
            urls("github"),
            [
                "https://github.com/",
                "https://github.com/a/b",
                "https://blog/",
                "https://x/github-tips",
                "https://notgithub.com/",
                "https://github.com/old",
            ]
        );
        assert_eq!(urls("")[0], "https://x/github-tips", "only by time");
        let pages = Pages::new(vec![(
            source("Chrome", ""),
            Some(vec![
                visit("https://a/", "徒步鞋怎么选", now - DAY),
                visit("https://b/", "三条徒步路线", now),
            ]),
        )]);
        let hits = pages.find("徒步", 0, now, |_| true);
        assert_eq!(hits[0].page.url, "https://b/", "the one of a moment ago");
    }

    #[test]
    fn a_page_with_several_addresses_is_there_once() {
        let shown = |visits: Vec<Visit>| {
            let pages = Pages::new(vec![(source("Chrome", ""), Some(visits))]);
            let hits = pages.find("", 0, 0, |_| true);
            hits.iter().map(|h| h.page.url.clone()).collect::<Vec<_>>()
        };
        let same = [
            "https://www.a.b/c/?id=1&utm_source=x",
            "http://A.b/c?id=1",
            "https://a.b/c?fbclid=y&id=1&spm_id_from=1.2&vd_source=z#part",
        ];
        let visits = |urls: &[&str], title: &str| {
            let one = |(n, url): (usize, &&str)| visit(url, title, 99 - n as i64);
            urls.iter().enumerate().map(one).collect::<Vec<_>>()
        };
        assert_eq!(shown(visits(&same, "Page")), same[..1]);
        assert_eq!(shown(visits(&same, "")), same, "nothing says so");
        let others = [
            "https://a.b/c?id=1",
            "https://a.b/c?id=2",
            "https://a.b/c",
            "https://a.b/#/one",
            "https://a.b/#/two",
            "https://x.a.b/c",
            "https://a.b/C",
            "https://a.b/c?id=a",
            "https://a.b/c?id=A",
            "https://a.b/c?q=%23one",
            "https://a.b/c?q=%23two",
            "https://a.b/c?q=x%26id=1",
            "https://a.b/c?q=x&id=1",
        ];
        assert_eq!(shown(visits(&others, "Page")), others);
        let mut two = visits(&same[..2], "Page");
        two[1].title = "Another".into();
        assert_eq!(shown(two).len(), 2);
    }

    #[test]
    fn of_one_page_the_last_visit_is_shown_however_often_it_was_visited_before() {
        let now = 100 * DAY;
        let often = Visit {
            count: 100,
            ..visit("https://a/?utm_source=x", "Page", now - DAY)
        };
        let pages = Pages::new(vec![
            (source("Chrome", ""), Some(vec![often])),
            (
                source("Edge", ""),
                Some(vec![
                    visit("https://a/", "Page", now),
                    visit("https://b/", "Page of today", now),
                ]),
            ),
        ]);
        let hits = pages.find("page", 0, now, |_| true);
        let shown = hits.iter().map(|h| (h.page.url.as_str(), h.source, h.time));
        // And it is as likely as it was before.
        assert!(shown.eq([("https://a/", 1, now), ("https://b/", 1, now)]));
    }

    #[test]
    fn an_address_is_shown_as_a_person_reads_it() {
        assert_eq!(shown("https://a.b/"), "a.b");
        assert_eq!(shown("https://www.a.b/www.c"), "a.b/www.c");
        assert_eq!(shown("http://a.b/%E4%BD%A0?q=%E5%A5%BD#x"), "a.b/你?q=好#x");
        assert_eq!(shown("file:///C:/a%20b.pdf"), "C:/a b.pdf");
        assert_eq!(shown("https://a/%"), "a/%");
        assert_eq!(shown("https://a/%4"), "a/%4");
        assert_eq!(shown("https://a/%你"), "a/%你");
    }
}
