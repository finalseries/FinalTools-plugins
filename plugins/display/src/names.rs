//! The names the person gave their monitors, kept by where Windows has each one: a line for each, the path, a tab and the
//! name.

/// Characters in a name: with its place after it, it is to fit beside its slider.
pub const MAX_NAME: usize = 24;
/// Names kept, the newest.
const MAX_KEPT: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// Path and name. The name is empty for a monitor whose name was taken away.
    kept: Vec<(String, String)>,
}

impl Names {
    pub fn read(record: &[u8]) -> Names {
        let text = String::from_utf8_lossy(record);
        let pair = |line: &str| {
            let (path, name) = line.split_once('\t')?;
            Some((path.to_string(), clean(name)))
        };
        Names {
            kept: text.lines().filter_map(pair).take(MAX_KEPT).collect(),
        }
    }

    pub fn record(&self) -> Vec<u8> {
        let line = |(path, name): &(String, String)| format!("{path}\t{name}\n");
        self.kept.iter().map(line).collect::<String>().into_bytes()
    }

    /// The name of the monitor at `path`, where `there` are the paths of all that are there now.
    pub fn of(&self, path: &str, there: &[String]) -> Option<&str> {
        let name = &self.kept[self.at(path, there)?].1;
        (!name.is_empty()).then_some(name)
    }

    /// Names it, or takes its name away when `name` is empty.
    pub fn give(&mut self, path: &str, there: &[String], name: &str) {
        let name = clean(name);
        match self.at(path, there) {
            Some(at) => drop(self.kept.remove(at)),
            None if name.is_empty() => return,
            None => {}
        }
        self.kept.retain(|(p, _)| p != path);
        self.kept.push((path.to_string(), name));
        let over = self.kept.len().saturating_sub(MAX_KEPT);
        self.kept.drain(..over);
    }

    /// The path has the socket in it. So a monitor without a name of its own takes that of one of its kind that is not
    /// there, as after it was put into another socket, when no other of either could be meant; but not one from before its
    /// own was taken away.
    fn at(&self, path: &str, there: &[String]) -> Option<usize> {
        let own = |path: &str| self.kept.iter().position(|(p, _)| p == path);
        let named = |path: &str| own(path).is_some_and(|at| !self.kept[at].1.is_empty());
        let mine = own(path);
        if named(path) {
            return mine;
        }
        let like = kind(path);
        let alike = |p: &&String| kind(p) == like && !named(p);
        if like.is_none() || there.iter().filter(alike).count() > 1 {
            return mine;
        }
        let gone = |(p, name): &(String, String)| {
            !name.is_empty() && kind(p) == like && !there.contains(p)
        };
        let since = mine.map_or(0, |at| at + 1);
        let mut gone = (since..self.kept.len()).filter(|i| gone(&self.kept[*i]));
        gone.next().filter(|_| gone.next().is_none()).or(mine)
    }
}

/// The maker and the kind in a path such as `\\?\DISPLAY#AUS27FE#5&1a2b3c4d&0&UID4352#{…}`.
fn kind(path: &str) -> Option<&str> {
    path.split('#').nth(1).filter(|k| !k.is_empty())
}

/// A name as it can be kept and shown.
pub fn clean(name: &str) -> String {
    let plain: String = name.chars().filter(|c| !c.is_control()).collect();
    let short: String = plain.trim().chars().take(MAX_NAME).collect();
    short.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(kind: &str, socket: u32) -> String {
        format!(r"\\?\DISPLAY#{kind}#5&1a2b3c4d&0&UID{socket}#{{e6f07b5f}}")
    }

    #[test]
    fn a_name_is_kept_and_taken_away() {
        let (a, b) = (path("AUS27FE", 1), path("DEL1234", 2));
        let there = [a.clone(), b.clone()];
        let mut names = Names::default();
        names.give(&b, &there, "  ");
        assert_eq!(names, Names::default());
        names.give(&a, &there, " 书桌\t屏\n ");
        names.give(&b, &there, &"长".repeat(99));
        let names = Names::read(&names.record());
        assert_eq!(names.of(&a, &there), Some("书桌屏"));
        assert_eq!(names.of(&b, &there), Some(&*"长".repeat(MAX_NAME)));
        let mut less = names.clone();
        less.give(&a, &there, "");
        assert_eq!(Names::read(&less.record()).of(&a, &there), None);
        assert_eq!(Names::read(b"\xff\xfe no tab\n\n"), Names::default());
    }

    #[test]
    fn a_name_goes_with_the_monitor_into_another_socket() {
        let own = |socket| path("AUS27FE", socket);
        let mut names = Names::default();
        names.give(&own(1), &[own(1)], "左");
        assert_eq!(names.of(&own(2), &[own(2)]), Some("左"));
        assert_eq!(names.of(&path("DEL1234", 2), &[path("DEL1234", 2)]), None);
        assert_eq!(names.of("", &[String::new()]), None);
        // The one it was given to is there, or it could be either of two.
        assert_eq!(names.of(&own(2), &[own(1), own(2)]), None);
        assert_eq!(names.of(&own(2), &[own(2), own(3)]), None);
        // Taken away there, it does not come back.
        let mut less = names.clone();
        less.give(&own(2), &[own(2)], "");
        assert_eq!(less.of(&own(2), &[own(2)]), None);
        // But one that was given since, in another socket, does come along, and is then kept here.
        less.give(&own(1), &[own(1)], "新");
        assert_eq!(less.of(&own(2), &[own(2)]), Some("新"));
        assert_eq!(less.of(&own(2), &[own(2), own(3)]), None);
        less.give(&own(2), &[own(2)], "新的");
        assert_eq!(less.of(&own(2), &[own(2)]), Some("新的"));
        assert_eq!(less.kept.len(), 1);
        // Two that are gone: neither.
        names.give(&own(2), &[own(1), own(2)], "右");
        assert_eq!(names.of(&own(3), &[own(3)]), None);
        assert_eq!(names.of(&own(3), &[own(3), own(1)]), Some("右"));
    }

    #[test]
    fn the_oldest_names_go_first() {
        let mut names = Names::default();
        for n in 0..=MAX_KEPT as u32 {
            names.give(&path(&format!("K{n}"), n), &[], "x");
        }
        assert_eq!(names.of(&path("K0", 0), &[]), None);
        assert_eq!(names.of(&path("K1", 1), &[]), Some("x"));
    }
}
