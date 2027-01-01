//! No text of a plug-in is in Chinese alone. It reads the sources: a literal with Chinese in it is the first of a pair,
//! `tr!("中文", "English")`, and the second of a pair has none.
//!
//! What is no text of the interface, such as a word a person may type or the data of a table, says why it is in one
//! language: `// One language: what is typed.` on its line or the line above holds for that statement's lines up to the
//! next blank line, and `//! One language: …` before the first code of a file for all of it. Tests are passed over.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const REASON: &str = "One language: ";

/// The plug-ins without English yet. One is looked at all the same once it has its first pair.
const NOT_YET: [&str; 24] = [
    "aiquota",
    "convert",
    "currency",
    "dictionary",
    "disk-health",
    "disk-space",
    "display",
    "editor",
    "gemini",
    "history",
    "homeassistant",
    "imagegen",
    "input-check",
    "localsend",
    "media-editor",
    "netspeed",
    "preview",
    "quick-ring",
    "retro",
    "roon",
    "sendlink",
    "storyboard",
    "system-monitor",
    "tinyimg",
];

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// An identifier, a number or one mark.
    Plain(String),
    /// A string, or a character.
    Text(String),
}

struct Read {
    /// Each with its line.
    tokens: Vec<(usize, Token)>,
    /// The lines that are in one language for a reason.
    excused: HashSet<usize>,
    whole: bool,
}

fn read(source: &str) -> Read {
    let c: Vec<char> = source.chars().collect();
    let (mut at, mut line) = (0, 1);
    let mut out = Read {
        tokens: Vec::new(),
        excused: HashSet::new(),
        whole: false,
    };
    let blank: Vec<bool> = source.lines().map(|l| l.trim().is_empty()).collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    while at < c.len() {
        let (from, began) = (at, line);
        let next = c.get(at + 1).copied();
        // `r"`, `r#"`, `br"`, `b"`, `c"`: the letters before the quote.
        let letters = c[at..]
            .iter()
            .take(2)
            .take_while(|c| matches!(c, 'b' | 'r' | 'c'))
            .count();
        let raw = c[at..at + letters].contains(&'r');
        let hashes = if raw {
            c[at + letters..].iter().take_while(|c| **c == '#').count()
        } else {
            0
        };
        if c[at] == '/' && next == Some('/') {
            while at < c.len() && c[at] != '\n' {
                at += 1;
            }
            let comment: String = c[from..at].iter().collect();
            if comment.contains(REASON) {
                // Of a module within the file it is no more than a comment.
                if comment.starts_with("//!") && out.tokens.is_empty() {
                    out.whole = true;
                }
                let mut on = began;
                while on <= blank.len() && !blank[on - 1] {
                    out.excused.insert(on);
                    on += 1;
                }
            }
        } else if c[at] == '/' && next == Some('*') {
            let mut deep = 0;
            loop {
                match (c.get(at), c.get(at + 1)) {
                    (Some('/'), Some('*')) => (deep, at) = (deep + 1, at + 2),
                    (Some('*'), Some('/')) => (deep, at) = (deep - 1, at + 2),
                    (Some('\n'), _) => (line, at) = (line + 1, at + 1),
                    (Some(_), _) => at += 1,
                    (None, _) => break,
                }
                if deep == 0 {
                    break;
                }
            }
        } else if c.get(at + letters + hashes) == Some(&'"') {
            at += letters + hashes + 1;
            let start = at;
            while at < c.len() {
                if c[at] == '\\' && !raw {
                    line += usize::from(c.get(at + 1) == Some(&'\n'));
                    at += 2;
                } else if c[at] == '"'
                    && c[at + 1..].iter().take_while(|c| **c == '#').count() >= hashes
                {
                    break;
                } else {
                    line += usize::from(c[at] == '\n');
                    at += 1;
                }
            }
            let text: String = c[start..at.min(c.len())].iter().collect();
            let text = if raw { text } else { unescaped(&text) };
            out.tokens.push((began, Token::Text(text)));
            at += 1 + hashes;
        } else if c[at] == '\'' {
            // A lifetime has no quote after its first letter.
            let end = match next {
                Some('\\') => c[at + 3..]
                    .iter()
                    .position(|c| *c == '\'')
                    .map(|n| at + 3 + n),
                _ => (c.get(at + 2) == Some(&'\'')).then_some(at + 2),
            };
            match end {
                Some(end) => {
                    let text: String = c[at + 1..end].iter().collect();
                    out.tokens.push((line, Token::Text(unescaped(&text))));
                    at = end + 1;
                }
                None => at += 1,
            }
        } else if is_word(c[at]) {
            while at < c.len() && is_word(c[at]) {
                at += 1;
            }
            out.tokens
                .push((line, Token::Plain(c[from..at].iter().collect())));
        } else {
            if !c[at].is_whitespace() {
                out.tokens.push((line, Token::Plain(c[at].to_string())));
            }
            line += usize::from(c[at] == '\n');
            at += 1;
        }
    }
    out
}

/// With its `\u{…}` as the letters they stand for. The other escapes stand for none that is looked for.
fn unescaped(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let number = rest.strip_prefix(r"\u{").and_then(|r| r.split_once('}'));
        let letter = number.and_then(|(n, after)| {
            let n = u32::from_str_radix(&n.replace('_', ""), 16).ok()?;
            Some((char::from_u32(n)?, after))
        });
        match letter {
            Some((letter, after)) => {
                out.push(letter);
                rest = after;
            }
            None => {
                let whole = rest.char_indices().nth(2).map_or(rest.len(), |(i, _)| i);
                out.push_str(&rest[..whole]);
                rest = &rest[whole..];
            }
        }
    }
    out + rest
}

fn plain(tokens: &[(usize, Token)], at: usize) -> &str {
    match tokens.get(at) {
        Some((_, Token::Plain(p))) => p,
        _ => "",
    }
}

/// The place after the item that begins at `at`: its block, or its `;`.
fn after_item(tokens: &[(usize, Token)], mut at: usize) -> usize {
    let mut deep = 0;
    while at < tokens.len() {
        match plain(tokens, at) {
            "{" | "(" | "[" => deep += 1,
            // The end of what it is in: its last, without a comma.
            "}" | ")" | "]" if deep == 0 => return at,
            "}" | ")" | "]" => {
                deep -= 1;
                if deep == 0 && plain(tokens, at) == "}" {
                    return at + 1;
                }
            }
            ";" | "," if deep == 0 => return at + 1,
            _ => {}
        }
        at += 1;
    }
    at
}

/// Without what is only there in tests, and the modules that are, by their files.
fn without_tests(tokens: &[(usize, Token)], beside: &Path) -> (Vec<(usize, Token)>, Vec<PathBuf>) {
    let (mut kept, mut files) = (Vec::new(), Vec::new());
    let mut at = 0;
    // The modules within the file that `at` is in, each with how deep its block is.
    let (mut deep, mut within) = (0, Vec::<(usize, &str)>::new());
    while at < tokens.len() {
        if plain(tokens, at) == "#" && plain(tokens, at + 1) == "[" {
            let mut end = at + 1;
            let mut deep = 0;
            loop {
                match plain(tokens, end) {
                    "[" | "(" => deep += 1,
                    "]" | ")" => deep -= 1,
                    _ => {}
                }
                end += 1;
                if deep == 0 || end >= tokens.len() {
                    break;
                }
            }
            let names: Vec<&str> = (at..end)
                .map(|i| plain(tokens, i))
                .filter(|p| p.chars().all(|c| c.is_alphabetic()))
                .collect();
            if names == ["cfg", "test"]
                || names == ["test"]
                || names == ["cfg", "all", "test", "windows"]
                || names == ["cfg", "all", "windows", "test"]
            {
                let mut item = end;
                while plain(tokens, item) == "#" {
                    item = after_attribute(tokens, item);
                }
                let after = after_item(tokens, item);
                let module = (item..after).find(|i| plain(tokens, *i) == "mod");
                if let Some(module) = module.filter(|m| plain(tokens, m + 2) == ";") {
                    let name = plain(tokens, module + 1);
                    let beside = within
                        .iter()
                        .fold(beside.to_path_buf(), |b, (_, m)| b.join(m));
                    files.extend([beside.join(format!("{name}.rs")), beside.join(name)]);
                }
                at = after;
                continue;
            }
        }
        match plain(tokens, at) {
            "{" => {
                deep += 1;
                if at >= 2 && plain(tokens, at - 2) == "mod" {
                    within.push((deep, plain(tokens, at - 1)));
                }
            }
            "}" => {
                within.pop_if(|(block, _)| *block == deep);
                deep = deep.saturating_sub(1);
            }
            _ => {}
        }
        kept.push(tokens[at].clone());
        at += 1;
    }
    (kept, files)
}

fn after_attribute(tokens: &[(usize, Token)], mut at: usize) -> usize {
    let mut deep = 0;
    loop {
        at += 1;
        match plain(tokens, at) {
            "[" => deep += 1,
            "]" => deep -= 1,
            _ => {}
        }
        if deep == 0 || at >= tokens.len() {
            return at + 1;
        }
    }
}

/// What begins a pair, as the tokens before its first text. The last is of a plug-in with a way of its own.
const BEGINS: [&[&str]; 5] = [
    &["tr", "!", "("],
    &["trf", "!", "("],
    &["zh", ":", "("],
    &["Text", ":", ":", "new", "("],
    &["Word", ":", ":", "new", "("],
];

/// Whether the tokens before `at` are these.
fn follows(tokens: &[(usize, Token)], at: usize, begin: &[&str]) -> bool {
    at >= begin.len()
        && begin
            .iter()
            .enumerate()
            .all(|(i, t)| plain(tokens, at - begin.len() + i) == *t)
}

/// Whether the text at `at` is the first of `lang.say("中文", "English")`, each of which may be a `format!`. Other things are
/// said as well, `bar.say("中文", cx)`, so there has to be a second text.
fn is_said_in_two(tokens: &[(usize, Token)], at: usize) -> bool {
    let mut next = at + 1;
    if follows(tokens, at, &[".", "say", "(", "format", "!", "("]) {
        let mut deep = 1;
        while deep > 0 && next < tokens.len() {
            match plain(tokens, next) {
                "(" | "[" | "{" => deep += 1,
                ")" | "]" | "}" => deep -= 1,
                _ => {}
            }
            next += 1;
        }
    } else if !follows(tokens, at, &[".", "say", "("]) {
        return false;
    }
    let second = next
        + if plain(tokens, next + 1) == "format" {
            4
        } else {
            1
        };
    plain(tokens, next) == "," && matches!(tokens.get(second), Some((_, Token::Text(_))))
}

/// Every literal of `tokens` that is off, with its line and what is wrong.
fn faults(read: &Read, tokens: &[(usize, Token)]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    if read.whole {
        return out;
    }
    let begins =
        |at: usize| BEGINS.iter().any(|b| follows(tokens, at, b)) || is_said_in_two(tokens, at);
    for (at, (line, token)) in tokens.iter().enumerate() {
        let Token::Text(text) = token else { continue };
        // A blank is compared with, not read: the wide space, and a filler that shows nothing.
        let shown = text.chars().any(|c| !c.is_whitespace() && c != '\u{ffa0}');
        if !shown || !lang::has_chinese(text) || read.excused.contains(line) || begins(at) {
            continue;
        }
        // An end of `'一'..='鿿'` is compared with too.
        let plain_at = |by: isize| at.checked_add_signed(by).map_or("", |i| plain(tokens, i));
        if plain_at(1) == "." && plain_at(2) == "."
            || plain_at(-1) == "=" && plain_at(-2) == "." && plain_at(-3) == "."
        {
            continue;
        }
        // NAME = "中文", "English";
        let word = at >= 2
            && plain(tokens, at - 1) == "="
            && plain(tokens, at + 1) == ","
            && matches!(tokens.get(at + 2), Some((_, Token::Text(_))))
            && plain(tokens, at + 3) == ";";
        if !word {
            out.push((*line, text.clone()));
        }
    }
    out
}

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for path in all.flatten().map(|e| e.path()) {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The sources of a crate.
fn of_crate(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    sources(&folder.join("src"), &mut files);
    files.sort();
    files
        .into_iter()
        .map(|f| {
            let source = std::fs::read_to_string(&f).unwrap();
            (f, source)
        })
        .collect()
}

/// Whether a crate is to have all its texts in both languages, also before its first pair.
fn must(group: &str, name: &str) -> bool {
    group == "plugins" && !NOT_YET.contains(&name)
}

/// The faults of a crate with these `files`. Unless it `must` have English, nothing for one that has no pair yet.
fn look(files: &[(PathBuf, String)], must: bool) -> Vec<String> {
    let (mut of_tests, mut all) = (Vec::new(), Vec::new());
    for (file, source) in files {
        let read = read(source);
        let own = matches!(
            file.file_stem().and_then(|s| s.to_str()),
            Some("mod" | "lib" | "main")
        );
        let beside = if own {
            file.parent().unwrap().to_path_buf()
        } else {
            file.with_extension("")
        };
        let (tokens, tests) = without_tests(&read.tokens, &beside);
        of_tests.extend(tests);
        // The last of them is another's, and so is a `Text` without this crate.
        let pairs = |at| BEGINS[..4].iter().any(|b| follows(&tokens, at, b));
        let uses = |at| (0..3).all(|n| plain(&tokens, at + n) == ["lang", ":", ":"][n]);
        let begun = [(0..tokens.len()).any(pairs), (0..tokens.len()).any(uses)];
        all.push((file, begun, faults(&read, &tokens)));
    }
    all.retain(|(file, ..)| !of_tests.iter().any(|t| file.starts_with(t)));
    let begun = (0..2).all(|of| all.iter().any(|(_, begun, _)| begun[of]));
    if !must && !begun {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (file, _, faults) in all {
        let of_file = |(line, text)| format!("{}:{line}: {text}", file.display());
        out.extend(faults.into_iter().map(of_file));
    }
    out
}

/// `LANG_CRATE=volume` looks at that one alone, also when it is one of those without English yet.
#[test]
fn no_text_is_in_chinese_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let only = std::env::var("LANG_CRATE").ok();
    let mut said = String::new();
    for group in ["plugins", "crates"] {
        let mut folders: Vec<PathBuf> = std::fs::read_dir(root.join(group))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        folders.sort();
        for folder in folders {
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            // This one's own are the two words between texts.
            if name == "lang" || only.as_ref().is_some_and(|o| *o != name) {
                continue;
            }
            let must = only.is_some() || must(group, &name);
            for fault in look(&of_crate(&folder), must) {
                writeln!(said, "{}", fault.trim_start_matches(r"\\?\")).unwrap();
            }
        }
    }
    assert!(
        said.is_empty(),
        "{} texts in one language:\n{said}",
        said.lines().count()
    );
}

#[test]
fn a_plug_in_without_any_english_is_found() {
    assert!(must("plugins", "new") && !must("plugins", NOT_YET[0]) && !must("crates", "new"));
    let look = |sources: [&str; 2], must| {
        let files = ["src/lib.rs", "src/a.rs"].map(PathBuf::from);
        let files: Vec<_> = files.into_iter().zip(sources.map(String::from)).collect();
        look(&files, must).len()
    };
    let chinese = "fn a() { f(\"甲\") }";
    assert_eq!(look(["mod a;", chinese], true), 1);
    // One that may be without is looked at from its first pair on, in whichever file that is; not for an example.
    assert_eq!(look(["mod a;", chinese], false), 0);
    assert_eq!(
        look(
            [
                "use lang::tr; mod a; fn b() { tr!(\"乙\", \"B\") }",
                chinese
            ],
            false
        ),
        1
    );
    for only in [
        "// lang::tr!(\"乙\", \"B\")\nmod a;",
        "mod a; fn b(lang: &str) { tr!(\"乙\", \"B\") }",
        "mod a; #[cfg(test)] mod tests { fn b() { lang::tr!(\"乙\", \"B\") } }",
    ] {
        assert_eq!(look([only, chinese], false), 0);
    }
}

fn of(source: &str) -> Vec<String> {
    let read = read(source);
    let (tokens, _) = without_tests(&read.tokens, Path::new("x"));
    faults(&read, &tokens)
        .into_iter()
        .map(|(line, text)| format!("{line} {text}"))
        .collect()
}

#[test]
fn the_files_of_tests_are_the_ones_of_the_module_they_are_in() {
    let file = |name: &str, source: &str| (PathBuf::from(name), source.to_string());
    let files = [
        file(
            "src/lib.rs",
            "mod data; mod nested { fn a() {} #[cfg(test)] mod data; } #[cfg(test)] mod tests;",
        ),
        file("src/data.rs", "f(\"甲\")"),
        file("src/nested/data.rs", "f(\"乙\")"),
        file("src/tests/more.rs", "f(\"丙\")"),
    ];
    let found = look(&files, true);
    assert!(found.len() == 1 && found[0].ends_with("甲"), "{found:?}");
}

#[test]
fn what_is_said_is_a_pair_only_with_a_second_text() {
    assert!(of("lang.say(\"甲\", \"A\")").is_empty());
    assert!(of("lang.say(format!(\"{}甲\", f(a)), format!(\"{}\", a))").is_empty());
    assert_eq!(of("bar.say(\"甲\", cx)"), ["1 甲"]);
    assert_eq!(of("bar.say(format!(\"{}甲\", f(a)), cx)"), ["1 {}甲"]);
    assert_eq!(of("bar.say(\"甲\")"), ["1 甲"]);
}

#[test]
fn what_is_found_and_what_is_not() {
    assert!(of("// 注释\n/* 注释 /* 里 */ 「 */ let a = tr!(\"甲\", \"A\");").is_empty());
    assert!(
        of("const A: Text = Text::new(\"甲\", \"A\"); trf!(zh: (\"{n} 项\"), en: (\"{n}\"))")
            .is_empty()
    );
    assert!(
        of("words! { A = \"甲\", \"A\"; } lang.say(format!(\"{a}甲\"), format!(\"{a}\"))")
            .is_empty()
    );
    assert_eq!(
        of("f(\"甲\");\nf('、'); f(r#\"a\"乙\"#); let x: &'a str = \"b\";"),
        ["1 甲", "2 、", "2 a\"乙"]
    );
    assert_eq!(
        of("tr!(\"甲\", \"A（\")"),
        ["1 A（"],
        "nor is the English in Chinese"
    );
    assert_eq!(
        of("#[cfg(test)]\nmod tests { f(\"甲\"); }\n#[test]\nfn a() { f(\"乙\") }\nf(\"丙\")"),
        ["5 丙"]
    );
    assert_eq!(
        of("enum E { A, #[cfg(test)] B }\nfn a() { f(\"甲\") }"),
        ["2 甲"]
    );
    assert_eq!(
        of("// One language: typed.\nf(\"甲\",\n\"乙\");\n\nf(\"丙\")"),
        ["5 丙"]
    );
    assert!(of("//! One language: data.\n\nf(\"甲\")").is_empty());
    assert_eq!(
        of("mod a {\n//! One language: data.\nf(\"甲\")\n}\n\nf(\"乙\")"),
        ["6 乙"]
    );
    // By its number too, but not where that is the text itself.
    assert_eq!(of(r#"tr!("甲", "a\u{7532}\n")"#), ["1 a甲\\n"]);
    assert_eq!(of(r"f('\u{75_32}')"), ["1 甲"]);
    assert!(of(r"f('\u{3000}'); f('\u{ffa0}')").is_empty());
    assert!(of("matches!(c, '一'..='鿿' | '㐀'..='䶿')").is_empty());
    assert!(of(r##"f("\\u{7532}"); f(r"\u{7532}"); f("\u{2014}")"##).is_empty());
}
