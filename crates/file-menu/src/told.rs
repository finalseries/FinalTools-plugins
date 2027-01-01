//! What is shown for which files.

use serde::{Deserialize, Serialize};

/// Where the DLL reads it: a value of its class.
pub const VALUE: &str = "Menu";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// What the entry is called that has all others.
    pub title: String,
    /// A file with a picture in it, its first.
    pub icon: Option<String>,
    pub groups: Vec<Group>,
}

/// What is shown for files whose names end like this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Without the dot, in lower case. None is in two groups.
    pub extensions: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub label: String,
    pub what: What,
    #[serde(default)]
    pub when: When,
    /// A line above it.
    #[serde(default)]
    pub line: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// The program is told this number.
    Do(u16),
    More(Vec<Item>),
}

/// When it is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct When {
    /// Not where all files have one of these at the end of their names.
    pub not: Vec<String>,
    /// Only where all of them have, if there is any here.
    pub only: Vec<String>,
    /// Only if one has more bytes than these.
    pub over: Option<u64>,
    /// Only for more than one file.
    pub several: bool,
    /// Only for one file.
    pub single: bool,
}

fn owned(extensions: &[&str]) -> Vec<String> {
    extensions.iter().map(|e| (*e).to_owned()).collect()
}

impl Item {
    pub fn new(label: impl Into<String>, number: u16) -> Item {
        Item {
            label: label.into(),
            what: What::Do(number),
            when: When::default(),
            line: false,
        }
    }

    pub fn more(label: impl Into<String>, items: Vec<Item>) -> Item {
        Item {
            what: What::More(items),
            ..Item::new(label, 0)
        }
    }

    pub fn not(mut self, extensions: &[&str]) -> Item {
        self.when.not = owned(extensions);
        self
    }

    pub fn only(mut self, extensions: &[&str]) -> Item {
        self.when.only = owned(extensions);
        self
    }

    pub fn over(mut self, bytes: u64) -> Item {
        self.when.over = Some(bytes);
        self
    }

    pub fn several(mut self) -> Item {
        self.when.several = true;
        self
    }

    pub fn single(mut self) -> Item {
        self.when.single = true;
        self
    }

    pub fn line(mut self) -> Item {
        self.line = true;
        self
    }

    fn does(&self, number: u16) -> bool {
        match &self.what {
            What::Do(n) => *n == number,
            What::More(items) => items.iter().any(|i| i.does(number)),
        }
    }
}

/// One that was selected.
#[derive(Clone, Debug)]
pub struct File {
    /// Without the dot, in lower case.
    pub extension: String,
    pub bytes: u64,
}

impl Told {
    pub fn group(&self, extension: &str) -> Option<&Group> {
        let has = |g: &&Group| g.extensions.iter().any(|e| e == extension);
        self.groups.iter().find(has)
    }

    /// What there is for these: nothing if it is so for one of them, and for different kinds what all of them have. In which order
    /// they are makes no difference.
    pub fn shown(&self, files: &[File]) -> Vec<Item> {
        if !files.iter().all(|f| self.group(&f.extension).is_some()) {
            return Vec::new();
        }
        let has = |g: &&Group| files.iter().any(|f| g.extensions.contains(&f.extension));
        let groups = self.groups.iter().filter(has);
        let each: Vec<_> = groups.map(|g| some(&g.items, files, &|_| true)).collect();
        let Some((first, others)) = each.split_first() else {
            return Vec::new();
        };
        let fits = |number| {
            let mut others = others.iter();
            others.all(|items| items.iter().any(|i| i.does(number)))
        };
        some(first, files, &fits)
    }
}

fn some(items: &[Item], files: &[File], fits: &dyn Fn(u16) -> bool) -> Vec<Item> {
    let mut all: Vec<Item> = Vec::new();
    // Of one that is not shown it stays.
    let mut line = false;
    for item in items {
        line |= item.line;
        let is = |of: &[String]| files.iter().all(|f| of.contains(&f.extension));
        let when = &item.when;
        if is(&when.not)
            || !(when.only.is_empty() || is(&when.only))
            || when.several && files.len() < 2
            || when.single && files.len() > 1
            || when
                .over
                .is_some_and(|o| files.iter().all(|f| f.bytes <= o))
        {
            continue;
        }
        let what = match &item.what {
            What::Do(number) if fits(*number) => What::Do(*number),
            What::Do(_) => continue,
            What::More(items) => match some(items, files, fits) {
                none if none.is_empty() => continue,
                items => What::More(items),
            },
        };
        all.push(Item {
            label: item.label.clone(),
            what,
            when: When::default(),
            line: line && !all.is_empty(),
        });
        line = false;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told() -> Told {
        let into = vec![
            Item::new("JPG", 1).not(&["jpg", "jpeg"]),
            Item::new("PNG", 2).not(&["png"]),
            Item::new("One", 3).several().line(),
        ];
        let small = vec![Item::new("5", 4).over(5), Item::new("1", 5).over(1)];
        Told {
            title: "Files".into(),
            icon: None,
            groups: vec![
                Group {
                    extensions: owned(&["jpg", "jpeg", "png", "bmp"]),
                    items: vec![
                        Item::more("Smaller", small).only(&["jpg", "jpeg", "png"]),
                        Item::more("Into", into),
                        Item::new("Bare", 6).line(),
                        Item::new("Look", 8).single(),
                    ],
                },
                Group {
                    extensions: owned(&["pdf"]),
                    items: vec![
                        Item::new("Pages", 7),
                        Item::new("One", 3).several(),
                        Item::new("To JPG", 1),
                        Item::new("Bare", 6).over(20),
                    ],
                },
            ],
        }
    }

    /// Each with a "|" before it if there is a line, and what is below it in brackets.
    fn says(items: &[Item]) -> String {
        let one = |i: &Item| {
            let below = match &i.what {
                What::Do(_) => String::new(),
                What::More(items) => format!("({})", says(items)),
            };
            format!("{}{}{below}", if i.line { "|" } else { "" }, i.label)
        };
        items.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn there_is_what_all_of_the_files_have() {
        let told = told();
        let shown = |files: &[(&str, u64)]| {
            let file = |(e, bytes): &(&str, u64)| File {
                extension: (*e).into(),
                bytes: *bytes,
            };
            says(&told.shown(&files.iter().map(file).collect::<Vec<_>>()))
        };
        assert_eq!(shown(&[("jpg", 1)]), "Into(PNG) |Bare Look");
        assert_eq!(shown(&[("jpeg", 3)]), "Smaller(1) Into(PNG) |Bare Look");
        assert_eq!(
            shown(&[("jpg", 9), ("png", 1)]),
            "Smaller(5 1) Into(JPG PNG |One) |Bare"
        );
        assert_eq!(shown(&[("bmp", 9)]), "Into(JPG PNG) |Bare Look");
        assert_eq!(shown(&[("pdf", 9)]), "Pages To JPG");
        assert_eq!(shown(&[("png", 9), ("pdf", 9)]), "Into(JPG |One)");
        assert_eq!(shown(&[("pdf", 9), ("png", 9)]), "Into(JPG |One)");
        // One of the kinds has it only for larger ones.
        assert_eq!(shown(&[("pdf", 9), ("png", 21)]), "Into(JPG |One) |Bare");
        assert_eq!(shown(&[("png", 9), ("exe", 9)]), "");
        assert_eq!(shown(&[]), "");
    }

    #[test]
    fn it_is_read_as_it_was_written() {
        let text = serde_json::to_string(&told()).unwrap();
        assert_eq!(serde_json::from_str::<Told>(&text).unwrap(), told());
    }
}
